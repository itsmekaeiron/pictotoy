//! Writes a fresh EXIF block (little-endian TIFF) from a list of fields. Used where a source
//! reports camera facts but has no EXIF block we can carry over as-is (camera raws).

/// A field value, by TIFF type.
#[derive(Debug, Clone)]
pub enum Value {
    Byte(Vec<u8>),
    Ascii(String),
    Short(u16),
    Long(u32),
    Rational(Vec<(u32, u32)>),
    /// A field copied from another TIFF: its type, count and value bytes (little-endian).
    Raw {
        ty: u16,
        count: u32,
        bytes: Vec<u8>,
    },
}

impl Value {
    fn ty(&self) -> u16 {
        match self {
            Value::Byte(_) => 1,
            Value::Ascii(_) => 2,
            Value::Short(_) => 3,
            Value::Long(_) => 4,
            Value::Rational(_) => 5,
            Value::Raw { ty, .. } => *ty,
        }
    }

    fn encode(&self) -> (u32, Vec<u8>) {
        match self {
            Value::Byte(b) => (b.len() as u32, b.clone()),
            Value::Ascii(s) => {
                let mut b: Vec<u8> = s.bytes().filter(|&c| c != 0).collect();
                b.push(0);
                (b.len() as u32, b)
            }
            Value::Short(v) => (1, v.to_le_bytes().to_vec()),
            Value::Long(v) => (1, v.to_le_bytes().to_vec()),
            Value::Rational(v) => (
                v.len() as u32,
                v.iter().flat_map(|(n, d)| n.to_le_bytes().into_iter().chain(d.to_le_bytes())).collect(),
            ),
            Value::Raw { count, bytes, .. } => (*count, bytes.clone()),
        }
    }
}

pub type Fields = Vec<(u16, Value)>;

const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_GPS_IFD: u16 = 0x8825;

/// Size of an IFD with its out-of-line data.
fn ifd_len(fields: &Fields) -> usize {
    let data: usize = fields.iter().map(|(_, v)| v.encode().1.len()).filter(|&n| n > 4).map(|n| n + (n & 1)).sum();
    2 + fields.len() * 12 + 4 + data
}

fn write_ifd(out: &mut Vec<u8>, fields: &Fields) {
    let start = out.len();
    let mut fields = fields.clone();
    fields.sort_by_key(|(tag, _)| *tag);
    let mut data_at = start + 2 + fields.len() * 12 + 4;
    let mut data = Vec::new();
    out.extend((fields.len() as u16).to_le_bytes());
    for (tag, value) in &fields {
        let (count, bytes) = value.encode();
        out.extend(tag.to_le_bytes());
        out.extend(value.ty().to_le_bytes());
        out.extend(count.to_le_bytes());
        if bytes.len() <= 4 {
            let mut inline = bytes;
            inline.resize(4, 0);
            out.extend(inline);
        } else {
            out.extend((data_at as u32).to_le_bytes());
            let padded = bytes.len() + (bytes.len() & 1);
            data.extend(&bytes);
            data.resize(data.len() + (padded - bytes.len()), 0);
            data_at += padded;
        }
    }
    out.extend(0u32.to_le_bytes()); // no next IFD
    out.extend(data);
}

/// Build EXIF with IFD0 fields plus optional EXIF and GPS sub-IFDs (omitted when empty).
pub fn build(ifd0: Fields, exif: Fields, gps: Fields) -> Vec<u8> {
    let mut ifd0 = ifd0;
    // Placeholder pointers first so the IFD0 length is final; patched below.
    if !exif.is_empty() {
        ifd0.push((TAG_EXIF_IFD, Value::Long(0)));
    }
    if !gps.is_empty() {
        ifd0.push((TAG_GPS_IFD, Value::Long(0)));
    }
    let exif_at = 8 + ifd_len(&ifd0);
    let gps_at = exif_at + if exif.is_empty() { 0 } else { ifd_len(&exif) };
    for (tag, value) in &mut ifd0 {
        match *tag {
            TAG_EXIF_IFD => *value = Value::Long(exif_at as u32),
            TAG_GPS_IFD => *value = Value::Long(gps_at as u32),
            _ => {}
        }
    }
    let mut out = b"II*\0".to_vec();
    out.extend(8u32.to_le_bytes());
    write_ifd(&mut out, &ifd0);
    if !exif.is_empty() {
        write_ifd(&mut out, &exif);
    }
    if !gps.is_empty() {
        write_ifd(&mut out, &gps);
    }
    out
}

/// A positive real as a rational with a sensible denominator.
pub fn rational(v: f64) -> (u32, u32) {
    if !v.is_finite() || v <= 0.0 {
        return (0, 1);
    }
    if v < 1.0 {
        // Exposure times: 1/250 rather than 4/1000.
        let inv = 1.0 / v;
        if (inv - inv.round()).abs() < 0.01 {
            return (1, inv.round() as u32);
        }
    }
    let den = 10_000u32;
    ((v * den as f64).round().min(u32::MAX as f64) as u32, den)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_exif_reads_back() {
        let exif = build(
            vec![(0x010F, Value::Ascii("Make".into())), (0x0112, Value::Short(1))],
            vec![(0x829A, Value::Rational(vec![rational(1.0 / 250.0)]))],
            vec![(0x0002, Value::Rational(vec![(52, 1), (22, 1), (0, 1)])), (0x0001, Value::Ascii("N".into()))],
        );
        assert_eq!(super::super::exif::orientation(&exif), Some(1));
        assert!(super::super::exif::has_gps(&exif));
        assert_eq!(super::super::exif::ifd0_tag_bytes(&exif, 0x010F).as_deref(), Some(&b"Make\0"[..]));
        assert_eq!(rational(1.0 / 250.0), (1, 250));
        assert_eq!(rational(2.8), (28_000, 10_000));
    }
}
