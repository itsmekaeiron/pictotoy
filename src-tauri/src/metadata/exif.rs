//! Minimal, bounds-checked EXIF (TIFF structure) editing done in place, so offsets never move
//! and everything we don't touch survives byte-for-byte.

const TAG_ORIENTATION: u16 = 0x0112;
const TAG_GPS_IFD: u16 = 0x8825;
const TYPE_SHORT: u16 = 3;
#[cfg_attr(not(test), allow(dead_code))]
const TYPE_LONG: u16 = 4;

#[derive(Clone, Copy)]
struct Tiff<'a> {
    data: &'a [u8],
    big_endian: bool,
}

#[derive(Clone, Copy)]
struct Entry {
    /// Offset of the 12-byte entry itself.
    at: usize,
    tag: u16,
    ty: u16,
    count: u32,
}

impl<'a> Tiff<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let big_endian = match data.get(..4)? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        Some(Self { data, big_endian })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at + 2)?.try_into().ok()?;
        Some(if self.big_endian { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at + 4)?.try_into().ok()?;
        Some(if self.big_endian { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
    }

    fn ifd0(&self) -> Option<usize> {
        self.u32(4).map(|o| o as usize)
    }

    fn entries(&self, ifd: usize) -> Option<impl Iterator<Item = Entry> + '_> {
        let count = self.u16(ifd)? as usize;
        // Reject IFDs that run off the end rather than reading a partial table.
        self.data.get(ifd + 2..ifd + 2 + count * 12)?;
        Some((0..count).filter_map(move |i| {
            let at = ifd + 2 + i * 12;
            Some(Entry { at, tag: self.u16(at)?, ty: self.u16(at + 2)?, count: self.u32(at + 4)? })
        }))
    }

    fn find(&self, ifd: usize, tag: u16) -> Option<Entry> {
        self.entries(ifd)?.find(|e| e.tag == tag)
    }

    fn gps_ifd(&self) -> Option<usize> {
        let entry = self.find(self.ifd0()?, TAG_GPS_IFD)?;
        let offset = self.u32(entry.at + 8)? as usize;
        (offset != 0).then_some(offset)
    }
}

fn type_size(ty: u16) -> Option<usize> {
    Some(match ty {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

/// EXIF orientation (1–8), if present and valid.
pub fn orientation(exif: &[u8]) -> Option<u16> {
    let tiff = Tiff::new(exif)?;
    let entry = tiff.find(tiff.ifd0()?, TAG_ORIENTATION)?;
    if entry.ty != TYPE_SHORT || entry.count < 1 {
        return None;
    }
    tiff.u16(entry.at + 8).filter(|o| (1..=8).contains(o))
}

/// Overwrite the orientation tag in place. Returns false if there is no tag to overwrite.
pub fn set_orientation(exif: &mut [u8], value: u16) -> bool {
    let Some(tiff) = Tiff::new(exif) else { return false };
    let big_endian = tiff.big_endian;
    let Some(entry) = tiff.ifd0().and_then(|ifd| tiff.find(ifd, TAG_ORIENTATION)) else { return false };
    if entry.ty != TYPE_SHORT {
        return false;
    }
    let bytes = if big_endian { value.to_be_bytes() } else { value.to_le_bytes() };
    exif[entry.at + 8..entry.at + 10].copy_from_slice(&bytes);
    true
}

/// Whether IFD0 of a TIFF structure (an EXIF blob or a whole TIFF file) contains `tag`.
pub fn ifd0_has_tag(tiff: &[u8], tag: u16) -> bool {
    Tiff::new(tiff).and_then(|t| t.find(t.ifd0()?, tag)).is_some()
}

/// The raw value bytes of an IFD0 tag of any type (e.g. ICC or XMP in a TIFF file).
pub fn ifd0_tag_bytes(tiff: &[u8], tag: u16) -> Option<Vec<u8>> {
    let t = Tiff::new(tiff)?;
    let entry = t.find(t.ifd0()?, tag)?;
    let size = type_size(entry.ty)?.checked_mul(entry.count as usize)?;
    let at = if size <= 4 { entry.at + 8 } else { t.u32(entry.at + 8)? as usize };
    tiff.get(at..at.checked_add(size)?).map(<[u8]>::to_vec)
}

pub fn has_gps(exif: &[u8]) -> bool {
    let Some(tiff) = Tiff::new(exif) else { return false };
    tiff.gps_ifd().and_then(|ifd| tiff.u16(ifd)).is_some_and(|count| count > 0)
}

/// Remove all GPS data. The GPS IFD is emptied (entry count 0) and every byte it referenced,
/// including out-of-line values, is zeroed so no coordinates remain anywhere in the blob.
/// Returns true if anything was removed.
pub fn strip_gps(exif: &mut [u8]) -> bool {
    let Some(tiff) = Tiff::new(exif) else { return false };
    let Some(ifd) = tiff.gps_ifd() else { return false };
    let Some(entries) = tiff.entries(ifd) else { return false };
    let entries: Vec<Entry> = entries.collect();
    if entries.is_empty() {
        return false;
    }

    let mut wipe: Vec<std::ops::Range<usize>> = Vec::new();
    for e in &entries {
        // The entry itself (tag, type, count, inline value).
        wipe.push(e.at..e.at + 12);
        // Out-of-line value, when it doesn't fit in the 4-byte field.
        let size = type_size(e.ty).and_then(|s| s.checked_mul(e.count as usize));
        if let Some(size) = size.filter(|&s| s > 4) {
            if let Some(off) = tiff.u32(e.at + 8).map(|o| o as usize) {
                if off.checked_add(size).is_some_and(|end| end <= exif.len()) {
                    wipe.push(off..off + size);
                }
            }
        }
    }
    for range in wipe {
        exif[range].fill(0);
    }
    // Entry count = 0; the next-IFD pointer that followed the table is left alone.
    exif[ifd..ifd + 2].fill(0);
    true
}

/// Build a small EXIF blob. Used by tests to create realistic sources.
#[cfg(test)]
pub fn build_test_exif(orientation: u16, gps: Option<(f64, f64)>) -> Vec<u8> {
    let mut b: Vec<u8> = b"II*\0".to_vec();
    b.extend(8u32.to_le_bytes());
    let entries: u16 = if gps.is_some() { 2 } else { 1 };
    b.extend(entries.to_le_bytes());
    // Orientation
    b.extend(TAG_ORIENTATION.to_le_bytes());
    b.extend(TYPE_SHORT.to_le_bytes());
    b.extend(1u32.to_le_bytes());
    b.extend((orientation as u32).to_le_bytes());
    let gps_ifd_at = 8 + 2 + entries as usize * 12 + 4;
    if gps.is_some() {
        b.extend(TAG_GPS_IFD.to_le_bytes());
        b.extend(TYPE_LONG.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend((gps_ifd_at as u32).to_le_bytes());
    }
    b.extend(0u32.to_le_bytes()); // next IFD
    if let Some((lat, lon)) = gps {
        // GPS IFD with GPSLatitude (2) and GPSLongitude (4), 3 RATIONALs each, stored out of line.
        let data_at = gps_ifd_at + 2 + 2 * 12 + 4;
        b.extend(2u16.to_le_bytes());
        for (i, tag) in [2u16, 4].into_iter().enumerate() {
            b.extend(tag.to_le_bytes());
            b.extend(5u16.to_le_bytes());
            b.extend(3u32.to_le_bytes());
            b.extend(((data_at + i * 24) as u32).to_le_bytes());
        }
        b.extend(0u32.to_le_bytes());
        for value in [lat, lon] {
            let (d, m, s) = (value.trunc(), (value.fract() * 60.0).trunc(), 0.0);
            for part in [d, m, s] {
                b.extend((part as u32).to_le_bytes());
                b.extend(1u32.to_le_bytes());
            }
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_orientation() {
        let mut exif = build_test_exif(6, None);
        assert_eq!(orientation(&exif), Some(6));
        assert!(set_orientation(&mut exif, 1));
        assert_eq!(orientation(&exif), Some(1));
    }

    #[test]
    fn strips_gps_and_wipes_coordinates() {
        let mut exif = build_test_exif(1, Some((52.37, 4.89)));
        assert!(has_gps(&exif));
        // The latitude degrees (52) are present as a rational numerator before stripping.
        assert!(exif.windows(8).any(|w| w == [52, 0, 0, 0, 1, 0, 0, 0]));
        assert!(strip_gps(&mut exif));
        assert!(!has_gps(&exif));
        assert!(!exif.windows(8).any(|w| w == [52, 0, 0, 0, 1, 0, 0, 0]));
        // Unrelated tags survive.
        assert_eq!(orientation(&exif), Some(1));
        // Idempotent.
        assert!(!strip_gps(&mut exif));
    }

    #[test]
    fn tolerates_truncated_and_garbage_input() {
        let exif = build_test_exif(3, Some((1.0, 2.0)));
        for len in 0..exif.len() {
            let mut cut = exif[..len].to_vec();
            let _ = orientation(&cut);
            let _ = has_gps(&cut);
            let _ = strip_gps(&mut cut);
        }
        assert_eq!(orientation(b"not exif"), None);
    }
}
