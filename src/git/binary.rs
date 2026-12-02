//! Binary file detection, image dimensions, preview caching, and byte-size formatting.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinaryFileInfo {
    pub path: String,
    pub kind: &'static str,
    pub old_size: Option<u64>,
    pub new_size: Option<u64>,
    pub old_dims: Option<(u32, u32)>,
    pub new_dims: Option<(u32, u32)>,
    pub is_image: bool,
    pub old_preview_path: Option<std::path::PathBuf>,
    pub preview_path: Option<std::path::PathBuf>,
}

pub fn read_file_head(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(max_bytes.min(8192));
    file.by_ref()
        .take(max_bytes as u64)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

pub fn detect_binary_kind(path: &str, head: &[u8]) -> &'static str {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "PNG Image";
    }
    if head.starts_with(&[0xff, 0xd8, 0xff]) {
        return "JPEG Image";
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return "GIF Image";
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return "WebP Image";
    }
    if head.starts_with(b"BM") && head.len() >= 26 {
        return "BMP Image";
    }
    if head.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return "ICO Icon";
    }
    if head.starts_with(b"%PDF-") {
        return "PDF Document";
    }
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return "ZIP Archive";
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        return "GZIP Archive";
    }
    if head.starts_with(b"\x00asm") {
        return "WebAssembly Module";
    }
    if head.starts_with(b"SQLite format 3\0") {
        return "SQLite Database";
    }
    if head.starts_with(b"\x7fELF") {
        return "ELF Executable";
    }
    if head.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
        || head.starts_with(&[0xfe, 0xed, 0xfa, 0xcf])
        || head.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
    {
        return "Mach-O Binary";
    }
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "PNG Image",
        "jpg" | "jpeg" => "JPEG Image",
        "gif" => "GIF Image",
        "webp" => "WebP Image",
        "bmp" => "BMP Image",
        "ico" => "ICO Icon",
        "icns" => "macOS Icon",
        "pdf" => "PDF Document",
        "zip" | "jar" | "apk" | "ipa" => "ZIP Archive",
        "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" => "Compressed Archive",
        "dmg" => "macOS Disk Image",
        "ttf" | "otf" | "woff" | "woff2" => "Font File",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "Audio File",
        "mp4" | "mov" | "mkv" | "webm" => "Video File",
        "db" | "sqlite" | "sqlite3" => "Database File",
        _ => "Binary File",
    }
}

pub fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG: 8-byte signature + 4-byte length + "IHDR" + 4-byte width + 4-byte height
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // GIF: "GIF87a"/"GIF89a" + little-endian u16 width, u16 height
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return (w > 0 && h > 0).then_some((w, h));
    }
    // BMP: "BM" + DIB header width/height at offsets 18..26
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return (w > 0 && h > 0).then_some((w, h));
    }
    // JPEG: scan SOF0..SOF3 markers
    if bytes.len() >= 4 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xff {
                break;
            }
            while i < bytes.len() && bytes[i] == 0xff {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0xd9 || marker == 0xda {
                break;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if matches!(marker, 0xc0..=0xc3) && i + 7 <= bytes.len() {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            if seg_len < 2 {
                break;
            }
            i += seg_len;
        }
    }
    None
}

pub fn write_preview_temp(key: &str, path: &str, bytes: &[u8]) -> Option<std::path::PathBuf> {
    if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
        return None;
    }
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("bin")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let dir = std::env::temp_dir().join("gitscylla-img-preview");
    std::fs::create_dir_all(&dir).ok()?;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes.iter().take(4096).chain(bytes.iter().rev().take(1024)) {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash ^= bytes.len() as u64;
    let safe_key: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(64)
        .collect();
    let out = dir.join(format!("{safe_key}_{hash:016x}.{ext}"));
    if !out.exists() {
        std::fs::write(&out, bytes).ok()?;
    }
    Some(out)
}

pub fn is_binary_bytes(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8000)];
    if sample.contains(&0) {
        return true;
    }
    match std::str::from_utf8(sample) {
        Ok(_) => false,
        Err(err) => {
            // Allow a truncated multi-byte UTF-8 sequence right at the 8000-byte boundary.
            !(err.error_len().is_none() && sample.len() == 8000 && err.valid_up_to() >= 7996)
        }
    }
}

pub fn is_binary_diff(diff: &str) -> bool {
    diff.lines().any(|line| {
        (line.starts_with("Binary files ") && line.ends_with(" differ"))
            || line == "GIT binary patch"
    })
}

pub fn is_image_path(path: &str) -> bool {
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    )
}

pub fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

pub fn show_file_bytes(root: &str, revision: &str, path: &str) -> Result<Vec<u8>, String> {
    let spec = format!("{revision}:{path}");
    git_bytes(root, &["cat-file", "blob", "--", &spec]).map(|(stdout, _)| stdout)
}

pub fn object_size(root: &str, revision: &str, path: &str) -> Option<u64> {
    let spec = format!("{revision}:{path}");
    let (stdout, _) = git_output(root, &["cat-file", "-s", "--", &spec]).ok()?;
    stdout.trim().parse::<u64>().ok()
}

