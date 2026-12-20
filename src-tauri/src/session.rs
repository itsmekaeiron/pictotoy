//! The last session (queued photos and their crops, looks and retouching), kept in the app data
//! folder so the queue comes back when Pictotoy is opened again. The frontend owns the format;
//! here it is only stored, replaced atomically so a crash mid-write never leaves half a file.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

const FILE: &str = "session.json";
const TEMP: &str = "session.json.partial";
/// Far more than any real queue needs: a bigger file is not ours, or is damaged.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The saved session, or None when there is none (or it can't be read).
pub fn load(dir: &Path) -> Option<String> {
    let file = path(dir);
    let len = fs::metadata(&file).ok()?.len();
    if len > MAX_BYTES {
        return None;
    }
    fs::read_to_string(file).ok()
}

/// Replace the saved session: written to a temporary file in the same folder, flushed, then
/// renamed over the old one.
pub fn save(dir: &Path, json: &str) -> Result<()> {
    fs::create_dir_all(dir).map_err(|source| Error::Write { path: dir.to_path_buf(), source })?;
    let target = path(dir);
    let temp = dir.join(TEMP);
    let written = fs::File::create(&temp)
        .and_then(|mut file| file.write_all(json.as_bytes()).and_then(|_| file.sync_all()))
        .and_then(|_| fs::rename(&temp, &target));
    written.map_err(|source| {
        let _ = fs::remove_file(&temp);
        Error::Write { path: target, source }
    })
}

pub fn clear(dir: &Path) -> Result<()> {
    let file = path(dir);
    match fs::remove_file(&file) {
        Err(source) if source.kind() != std::io::ErrorKind::NotFound => Err(Error::Write { path: file, source }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_saved_replaced_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("app");
        assert_eq!(load(&folder), None);
        save(&folder, r#"{"version":1}"#).unwrap();
        assert_eq!(load(&folder).as_deref(), Some(r#"{"version":1}"#));
        save(&folder, r#"{"version":1,"items":[]}"#).unwrap();
        assert_eq!(load(&folder).as_deref(), Some(r#"{"version":1,"items":[]}"#));
        // Only the session file is left: no temporary files.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        clear(&folder).unwrap();
        assert_eq!(load(&folder), None);
        clear(&folder).unwrap();
    }
}
