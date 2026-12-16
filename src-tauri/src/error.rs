//! Typed errors. Every variant maps to a short, human-readable message for the UI plus an
//! optional technical detail line, so the frontend never has to interpret Rust error text.

use std::path::PathBuf;

use serde::Serialize;

use crate::registry::FormatId;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: std::io::Error },
    #[error("could not write {path}: {source}")]
    Write { path: PathBuf, source: std::io::Error },
    #[error("unrecognized file format")]
    UnknownFormat,
    #[error("{0} files cannot be read yet")]
    ReadUnsupported(FormatId),
    #[error("{0} files cannot be written")]
    WriteUnsupported(FormatId),
    #[error("could not decode {format}: {detail}")]
    Decode { format: FormatId, detail: String },
    #[error("could not encode {format}: {detail}")]
    Encode { format: FormatId, detail: String },
    #[error("image is too large ({width}×{height})")]
    TooLarge { width: u32, height: u32 },
    #[error("output already exists: {0}")]
    Exists(PathBuf),
    #[error("refusing to overwrite the source file {0}")]
    WouldOverwriteSource(PathBuf),
    #[error("color management failed: {0}")]
    Color(String),
    /// Upscaling failed or can't run; the text is written for the user.
    #[error("upscaling: {0}")]
    Upscale(String),
    /// Reading the clipboard failed; the text is written for the user.
    #[error("clipboard: {0}")]
    Clipboard(String),
    /// The update check failed; the text is written for the user.
    #[error("update check: {0}")]
    Update(String),
    #[error("cancelled")]
    Cancelled,
    #[error("the view is no longer in memory")]
    ViewExpired,
    #[error("internal error: {0}")]
    Internal(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn decode(format: FormatId, detail: impl std::fmt::Display) -> Self {
        Self::Decode { format, detail: detail.to_string() }
    }

    pub fn encode(format: FormatId, detail: impl std::fmt::Display) -> Self {
        Self::Encode { format, detail: detail.to_string() }
    }

    fn code(&self) -> &'static str {
        match self {
            Self::Read { .. } => "read",
            Self::Write { .. } => "write",
            Self::UnknownFormat => "unknownFormat",
            Self::ReadUnsupported(_) => "readUnsupported",
            Self::WriteUnsupported(_) => "writeUnsupported",
            Self::Decode { .. } => "decode",
            Self::Encode { .. } => "encode",
            Self::TooLarge { .. } => "tooLarge",
            Self::Exists(_) => "exists",
            Self::WouldOverwriteSource(_) => "overwriteSource",
            Self::Color(_) => "color",
            Self::Upscale(_) => "upscale",
            Self::Clipboard(_) => "clipboard",
            Self::Update(_) => "update",
            Self::Cancelled => "cancelled",
            Self::ViewExpired => "viewExpired",
            Self::Internal(_) => "internal",
        }
    }

    /// One sentence for the UI: what happened, in the user's terms.
    fn message(&self) -> String {
        match self {
            Self::Read { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
                "The file no longer exists.".into()
            }
            Self::Read { source, .. } if source.kind() == std::io::ErrorKind::PermissionDenied => {
                "Pictotoy doesn't have permission to read this file.".into()
            }
            Self::Read { .. } => "The file couldn't be read.".into(),
            Self::Write { source, .. } if source.kind() == std::io::ErrorKind::PermissionDenied => {
                "Pictotoy doesn't have permission to write to the destination folder.".into()
            }
            Self::Write { .. } => "The output file couldn't be written.".into(),
            Self::UnknownFormat => "This doesn't look like an image Pictotoy can read.".into(),
            Self::ReadUnsupported(f) => format!("{f} files can't be opened yet."),
            Self::WriteUnsupported(f) => format!("Pictotoy can't save {f} files."),
            Self::Decode { format, .. } => {
                format!("This {format} file is damaged or uses a feature that isn't supported.")
            }
            Self::Encode { format, .. } => format!("Saving as {format} failed."),
            Self::TooLarge { width, height } => format!("The image is too large to process ({width} × {height})."),
            Self::Exists(_) => "A file with that name already exists.".into(),
            Self::WouldOverwriteSource(_) => "The output would replace the original file, so it was skipped.".into(),
            Self::Color(_) => "The image's color profile couldn't be processed.".into(),
            Self::Upscale(why) => {
                let mut s = why.clone();
                if let Some(first) = s.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                if !s.ends_with('.') {
                    s.push('.');
                }
                s
            }
            Self::Clipboard(why) | Self::Update(why) => why.clone(),
            Self::Cancelled => "Cancelled.".into(),
            Self::ViewExpired => "The preview needs to be reloaded.".into(),
            Self::Internal(_) => "Something went wrong inside Pictotoy.".into(),
        }
    }
}

/// Run `f`, turning a panic into `Error::Internal` so one bad file can't take a worker down.
pub fn catch<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let msg = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a worker panicked".into());
        Err(Error::Internal(msg))
    })
}

/// The shape errors take on the IPC boundary.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiError {
    pub code: &'static str,
    pub message: String,
    pub detail: String,
}

impl From<&Error> for UiError {
    fn from(error: &Error) -> Self {
        Self { code: error.code(), message: error.message(), detail: error.to_string() }
    }
}

impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        UiError::from(self).serialize(serializer)
    }
}
