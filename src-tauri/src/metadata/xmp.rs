//! XMP GPS handling. XMP is RDF/XML; GPS lives in `exif:GPS*` properties, written either as
//! attributes (`exif:GPSLatitude="52,22.2N"`) or as elements (`<exif:GPSLatitude>…</…>`).

const PREFIX: &str = "exif:GPS";

pub fn has_gps(xmp: &[u8]) -> bool {
    std::str::from_utf8(xmp).is_ok_and(|s| s.contains(PREFIX))
}

/// Remove every `exif:GPS*` attribute and element. Non-UTF-8 packets are returned unchanged
/// (`None`), and the caller drops them rather than risk leaking a location.
pub fn strip_gps(xmp: &[u8]) -> Option<Vec<u8>> {
    let mut s = std::str::from_utf8(xmp).ok()?.to_string();
    while let Some(start) = s.find(PREFIX) {
        let name_end = start
            + s[start..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == ':' || c == '_'))
                .unwrap_or(s.len() - start);
        let name = s[start..name_end].to_string();
        if start > 0 && s.as_bytes()[start - 1] == b'<' {
            // Element: <exif:GPSx ...>…</exif:GPSx>  or  <exif:GPSx .../>
            let open = start - 1;
            let tag_end = match s[open..].find('>') {
                Some(i) => open + i,
                None => break,
            };
            let end = if s.as_bytes()[tag_end - 1] == b'/' {
                tag_end + 1
            } else {
                let close = format!("</{name}>");
                match s[tag_end..].find(&close) {
                    Some(i) => tag_end + i + close.len(),
                    None => break,
                }
            };
            s.replace_range(open..end, "");
        } else {
            // Attribute: exif:GPSx="…" (or single quotes), plus the whitespace before it.
            let rest = &s[name_end..];
            let Some(eq) = rest.find('=') else { break };
            let after_eq = name_end + eq + 1;
            let quote = s[after_eq..].chars().find(|c| !c.is_whitespace());
            let Some(q @ ('"' | '\'')) = quote else { break };
            let q_at = after_eq + s[after_eq..].find(q).unwrap();
            let Some(close) = s[q_at + 1..].find(q) else { break };
            let end = q_at + 1 + close + 1;
            let ws_start = s[..start].trim_end().len();
            s.replace_range(ws_start..end, "");
        }
    }
    // If anything slipped through (malformed XML), refuse to return it.
    (!s.contains(PREFIX)).then(|| s.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_attributes_and_elements() {
        let xmp = br#"<rdf:Description exif:GPSLatitude="52,22.2N" tiff:Make="Apple" exif:GPSLongitude='4,53.4E'>
<exif:GPSAltitude>12/1</exif:GPSAltitude><exif:GPSTimeStamp/><dc:title>Keep</dc:title></rdf:Description>"#;
        assert!(has_gps(xmp));
        let out = String::from_utf8(strip_gps(xmp).unwrap()).unwrap();
        assert!(!out.contains("GPS"), "{out}");
        assert!(out.contains(r#"tiff:Make="Apple""#));
        assert!(out.contains("<dc:title>Keep</dc:title>"));
    }

    #[test]
    fn leaves_gps_free_xmp_alone() {
        let xmp = br#"<x:xmpmeta><dc:title>Hi</dc:title></x:xmpmeta>"#;
        assert_eq!(strip_gps(xmp).unwrap(), xmp);
    }
}
