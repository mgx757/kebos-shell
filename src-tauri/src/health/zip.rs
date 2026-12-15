//! A minimal `.zip` writer: stored (uncompressed) entries, enough for the
//! reports export. Every entry is small, so ZIP64 is never needed.

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// 1980-01-01 00:00, the earliest DOS time.
const DOS_TIME: u16 = 0;
const DOS_DATE: u16 = (1 << 5) | 1;

/// A name that stays inside the folder it is unpacked into.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && name.split('/').all(|part| !part.is_empty() && part != "..")
}

/// The archive holding `entries`, each `(name, contents)`, in order. `None` if
/// something doesn't fit this format (no ZIP64) or a name could leave its folder,
/// so a damaged archive is never written.
pub fn stored(entries: &[(String, Vec<u8>)]) -> Option<Vec<u8>> {
    let count = u16::try_from(entries.len()).ok()?;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        if !safe_name(name) {
            return None;
        }
        let offset = u32::try_from(out.len()).ok()?;
        let (crc, size, name_len) = (
            crc32(data),
            u32::try_from(data.len()).ok()?,
            u16::try_from(name.len()).ok()?,
        );
        // Local file header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        for value in [20u16, 0, 0, DOS_TIME, DOS_DATE] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in [crc, size, size] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        for value in [20u16, 20, 0, 0, DOS_TIME, DOS_DATE] {
            central.extend_from_slice(&value.to_le_bytes());
        }
        for value in [crc, size, size] {
            central.extend_from_slice(&value.to_le_bytes());
        }
        for value in [name_len, 0, 0, 0, 0] {
            central.extend_from_slice(&value.to_le_bytes());
        }
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let (central_offset, central_size) = (
        u32::try_from(out.len()).ok()?,
        u32::try_from(central.len()).ok()?,
    );
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    for value in [0u16, 0, count, count] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    u32::try_from(out.len()).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn archive_lists_every_entry_with_its_contents() {
        let entries = vec![
            ("reports/2026-11-11.json".to_string(), b"{}".to_vec()),
            ("memory-history.csv".to_string(), b"time,app\n".to_vec()),
        ];
        let zip = stored(&entries).unwrap();
        assert_eq!(&zip[..4], b"PK\x03\x04");
        let end = zip.len() - 22;
        assert_eq!(&zip[end..end + 4], b"PK\x05\x06");
        assert_eq!(u16::from_le_bytes([zip[end + 10], zip[end + 11]]), 2);
        for (name, data) in &entries {
            let at = zip
                .windows(name.len())
                .position(|w| w == name.as_bytes())
                .unwrap();
            assert_eq!(
                &zip[at + name.len()..at + name.len() + data.len()],
                &data[..]
            );
        }
    }

    #[test]
    fn names_that_could_leave_the_folder_or_overflow_the_format_are_refused() {
        for name in ["../x", "a/../x", "/x", "C:x", "a\\b", "", "a//b"] {
            assert!(stored(&[(name.to_string(), vec![])]).is_none(), "{name}");
        }
        assert!(stored(&[("a".repeat(70_000), vec![])]).is_none());
        let many: Vec<(String, Vec<u8>)> = (0..70_000).map(|i| (format!("{i}"), vec![])).collect();
        assert!(stored(&many).is_none());
        assert!(stored(&[("reports/2026-11-10.json".to_string(), vec![0; 10])]).is_some());
    }
}
