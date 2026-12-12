//! Broad file types, judged by extension only.

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileType {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Font,
    Other,
}

/// The lowercase extension, or an empty string.
pub fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

pub fn of(path: &Path) -> FileType {
    match extension(path).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp"
        | "svg" | "avif" | "psd" | "raw" | "cr2" | "nef" | "arw" | "dng" => FileType::Image,
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "mpg" | "mpeg" => FileType::Video,
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "aif" | "aiff" => FileType::Audio,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pages" | "numbers" | "key"
        | "csv" | "rtf" | "odt" | "epub" => FileType::Document,
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" => FileType::Archive,
        "ttf" | "otf" | "woff" | "woff2" | "ttc" => FileType::Font,
        _ => FileType::Other,
    }
}
