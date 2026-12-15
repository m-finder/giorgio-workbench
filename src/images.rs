use cpui::Bitmap;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn load(path: &Path) -> Result<Bitmap, String> {
    let rgba = image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|error| error.to_string())?
        .decode()
        .map_err(|error| error.to_string())?
        .to_rgba8();
    Bitmap::from_rgba(rgba.width(), rgba.height(), rgba.into_raw())
        .ok_or_else(|| "无法解析图片".into())
}

pub(crate) fn resolve(root: &Path, document: &Path, target: &str) -> Option<PathBuf> {
    let target = percent_encoding::percent_decode_str(target)
        .decode_utf8()
        .ok()?;
    let target = target.strip_prefix("file://").unwrap_or(&target);
    #[cfg(windows)]
    let target = if target.starts_with('/') && target.as_bytes().get(2) == Some(&b':') {
        &target[1..]
    } else {
        target
    };
    let target = Path::new(target);
    let relative = root
        .join(document.parent().unwrap_or(Path::new("")))
        .join(target);
    if relative.is_file() {
        return Some(relative);
    }
    let absolute = root.join(target);
    if absolute.is_file() {
        return Some(absolute);
    }
    find(root, target)
}

fn find(directory: &Path, target: &Path) -> Option<PathBuf> {
    let mut entries = fs::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let file_type = entry.file_type().ok()?;
        if file_type.is_dir() {
            if let Some(path) = find(&entry.path(), target) {
                return Some(path);
            }
        } else if file_type.is_file() && entry.path().ends_with(target) {
            return Some(entry.path());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_root_and_obsidian_attachment_paths() {
        let root = crate::tests::TestWorkspace::new();
        fs::create_dir_all(root.0.join("notes/week")).unwrap();
        fs::create_dir_all(root.0.join("attachments/screenshots")).unwrap();
        for path in ["notes/week/截图 1.png", "attachments/screenshots/证书.png"] {
            fs::write(root.0.join(path), include_bytes!("../assets/gw.png")).unwrap();
        }
        let document = Path::new("notes/week/note.md");
        assert_eq!(
            [
                "截图%201.png",
                "../../attachments/screenshots/证书.png",
                "attachments/screenshots/证书.png",
                "证书.png",
                "screenshots/证书.png"
            ]
            .map(|target| resolve(&root.0, document, target)),
            [
                "notes/week/截图 1.png",
                "notes/week/../../attachments/screenshots/证书.png",
                "attachments/screenshots/证书.png",
                "attachments/screenshots/证书.png",
                "attachments/screenshots/证书.png"
            ]
            .map(|path| Some(root.0.join(path))),
        );
    }

    #[test]
    fn decodes_every_image_format_listed_in_the_sidebar() {
        let root = crate::tests::TestWorkspace::new();
        let pixels = image::RgbImage::from_pixel(3, 2, image::Rgb([212, 48, 64]));
        for extension in ["png", "jpg", "jpeg", "gif", "webp"] {
            let path = root.0.join(format!("photo.{extension}"));
            pixels.save(&path).unwrap();
            assert_eq!(load(&path).unwrap().size(), (3, 2), "{extension}");
        }
    }
}
