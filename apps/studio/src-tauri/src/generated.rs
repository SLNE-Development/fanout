//! Files the Studio generates in the webview (thumbnails from the thumbnail editor). The webview cannot write
//! files itself, and uploads to the Hub stream from a local path, so the encoded image is handed over here
//! as a raw request body and stored in `<cache>/media/generated` (inside the asset protocol scope).

use std::path::Path;

use tauri::AppHandle;
use tauri::ipc::{InvokeBody, Request};

use crate::engine::{self, hash_key};
use crate::error::{AppError, AppResult};

/// Upper bound for one generated image (the thumbnail editor targets < 2 MB).
const MAX_BYTES: usize = 10 * 1024 * 1024;

/// Image formats the editor may write, by their magic bytes.
fn detect(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

/// Stores a PNG/JPEG sent as the raw invoke body and returns its local path. The file name is the content
/// hash, so repeated exports of the same image reuse one file; the format comes from the bytes, never from
/// the caller.
#[tauri::command]
pub async fn save_generated_image(app: AppHandle, request: Request<'_>) -> AppResult<String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(AppError::invalid("Das Bild wurde nicht als Datei übergeben."));
    };
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(AppError::invalid("Das Bild ist leer oder zu groß."));
    }
    let ext = detect(bytes).ok_or_else(|| AppError::invalid("Nur PNG- und JPEG-Bilder können gespeichert werden."))?;
    let dir = engine::media_cache(&app, "generated")?;
    let target = dir.join(format!("{}.{ext}", hash_key(&[bytes.as_slice()])));
    if !tokio::fs::metadata(&target).await.is_ok_and(|m| m.len() as usize == bytes.len()) {
        let tmp = target.with_extension(format!("{ext}.part"));
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &target).await?;
    }
    Ok(target.to_string_lossy().into_owned())
}

/// Copies a generated image to a file the user chose in a save dialog ("Speichern unter …").
#[tauri::command]
pub async fn export_generated_image(app: AppHandle, source: String, target: String) -> AppResult<()> {
    engine::plain_local_path(&source)?;
    let dir = engine::media_cache(&app, "generated")?.canonicalize()?;
    let src = Path::new(&source).canonicalize().map_err(|_| AppError::invalid("Das Bild wurde nicht gefunden."))?;
    if !src.starts_with(&dir) {
        return Err(AppError::invalid("Nur erzeugte Bilder können gespeichert werden."));
    }
    let dst = Path::new(&target);
    let ext = dst.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !dst.is_absolute() || !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        return Err(AppError::invalid("Ungültiger Zielpfad."));
    }
    fanout_media::paths::check_local_path(&target).map_err(|_| AppError::invalid("Ungültiger Zielpfad."))?;
    tokio::fs::copy(&src, dst).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::detect;

    #[test]
    fn detects_png_and_jpeg_only() {
        assert_eq!(detect(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]), Some("png"));
        assert_eq!(detect(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(detect(b"<svg"), None);
        assert_eq!(detect(&[]), None);
    }
}
