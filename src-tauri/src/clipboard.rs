//! Pasting into the queue: files copied in the file manager, or a picture copied from anywhere.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Paths to queue for what the clipboard holds. Copied files come back as they are; a copied
/// picture is saved as a PNG in `folder` (created if needed). Empty when the clipboard holds
/// neither.
pub fn paste(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| Error::Clipboard(format!("The clipboard can't be read ({e}).")))?;
    if let Ok(files) = clipboard.get().file_list() {
        let files: Vec<PathBuf> = files.into_iter().filter(|p| p.exists()).collect();
        if !files.is_empty() {
            return Ok(files);
        }
    }
    let picture = match clipboard.get_image() {
        Ok(picture) => picture,
        Err(arboard::Error::ContentNotAvailable) => return Ok(Vec::new()),
        Err(e) => return Err(Error::Clipboard(format!("The copied picture can't be read ({e})."))),
    };
    let (width, height) = (picture.width as u32, picture.height as u32);
    let mut rgba = picture.bytes.into_owned();
    // Some apps put a bitmap without alpha on the clipboard, which reads as fully transparent.
    if rgba.chunks_exact(4).all(|p| p[3] == 0) {
        rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    let image = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| Error::Clipboard("The copied picture has an unexpected size.".into()))?;
    let path = save(folder, &image)?;
    Ok(vec![path])
}

/// Save as `Pasted image N.png`, the first N that's free. Opaque pictures drop the alpha channel.
fn save(folder: &Path, image: &image::RgbaImage) -> Result<PathBuf> {
    std::fs::create_dir_all(folder).map_err(|source| Error::Write { path: folder.to_path_buf(), source })?;
    let path = (1u32..)
        .map(|n| folder.join(format!("Pasted image {n}.png")))
        .find(|p| !p.exists())
        .expect("a free name");
    let opaque = image.pixels().all(|p| p[3] == 255);
    let result = if opaque {
        image::DynamicImage::ImageRgba8(image.clone()).to_rgb8().save(&path)
    } else {
        image.save(&path)
    };
    result.map_err(|e| Error::Write { path: path.clone(), source: std::io::Error::other(e) })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_pictures_get_free_names_and_keep_alpha_only_when_used() {
        let dir = tempfile::tempdir().unwrap();
        let opaque = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        let first = save(dir.path(), &opaque).unwrap();
        assert_eq!(first.file_name().unwrap(), "Pasted image 1.png");
        assert_eq!(image::open(&first).unwrap().color(), image::ColorType::Rgb8);
        let clear = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 128]));
        let second = save(dir.path(), &clear).unwrap();
        assert_eq!(second.file_name().unwrap(), "Pasted image 2.png");
        assert_eq!(image::open(&second).unwrap().color(), image::ColorType::Rgba8);
    }
}
