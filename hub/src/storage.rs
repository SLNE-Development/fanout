//! Files in SeaweedFS (S3 API). Uploads are streamed from the request body in parts, never held in memory.

use std::sync::Arc;

use axum::body::Body;
use futures::StreamExt;
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt, WriteMultipart};

use crate::config::S3Config;
use crate::error::{AppError, AppResult};

pub fn s3(cfg: &S3Config) -> Result<Arc<AmazonS3>, String> {
    let store = AmazonS3Builder::new()
        .with_endpoint(&cfg.endpoint)
        .with_bucket_name(&cfg.bucket)
        .with_access_key_id(&cfg.access_key)
        .with_secret_access_key(&cfg.secret_key)
        .with_region(&cfg.region)
        .with_allow_http(true)
        .with_virtual_hosted_style_request(false)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(store))
}

const PART_SIZE: usize = 8 * 1024 * 1024;

/// Streams `body` to `key`; fails (and aborts the upload) once more than `max_bytes` arrived. Returns the size.
pub async fn put_stream(store: &dyn ObjectStore, key: &str, body: Body, max_bytes: u64) -> AppResult<u64> {
    let upload = store.put_multipart(&Path::from(key)).await?;
    let mut writer = WriteMultipart::new_with_chunk_size(upload, PART_SIZE);
    let mut stream = body.into_data_stream();
    let mut size: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                let _ = writer.abort().await;
                return Err(AppError::Validation(format!("Upload abgebrochen: {e}")));
            }
        };
        size += chunk.len() as u64;
        if size > max_bytes {
            let _ = writer.abort().await;
            return Err(AppError::Validation(format!(
                "Datei ist zu groß (maximal {} MB)",
                max_bytes / 1024 / 1024
            )));
        }
        writer.wait_for_capacity(4).await?;
        writer.write(&chunk);
    }
    if size == 0 {
        let _ = writer.abort().await;
        return Err(AppError::Validation("Die Datei ist leer".into()));
    }
    writer.finish().await?;
    Ok(size)
}

pub async fn get_body(store: &dyn ObjectStore, key: &str) -> AppResult<Body> {
    let result = store.get(&Path::from(key)).await?;
    Ok(Body::from_stream(result.into_stream()))
}

pub async fn get_bytes(store: &dyn ObjectStore, key: &str) -> AppResult<bytes::Bytes> {
    Ok(store.get(&Path::from(key)).await?.bytes().await?)
}

/// The object from `offset` to its end as a byte stream (resumed uploads).
pub async fn stream_from(
    store: &dyn ObjectStore,
    key: &str,
    offset: u64,
) -> AppResult<futures::stream::BoxStream<'static, object_store::Result<bytes::Bytes>>> {
    let options = object_store::GetOptions { range: (offset > 0).then_some(object_store::GetRange::Offset(offset)), ..Default::default() };
    Ok(store.get_opts(&Path::from(key), options).await?.into_stream())
}

/// A byte range `[start, end)` of an object, for chunked platform uploads.
pub async fn get_range(store: &dyn ObjectStore, key: &str, start: u64, end: u64) -> AppResult<bytes::Bytes> {
    Ok(store.get_range(&Path::from(key), start..end).await?)
}

pub async fn delete(store: &dyn ObjectStore, key: &str) -> AppResult<()> {
    match store.delete(&Path::from(key)).await {
        Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Guesses a content type from the file name when the client sent none.
pub fn content_type_for(filename: &str, sent: Option<&str>) -> String {
    if let Some(ct) = sent.filter(|ct| !ct.is_empty() && *ct != "application/octet-stream") {
        return ct.to_owned();
    }
    let ext = filename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "vtt" => "text/vtt",
        "srt" => "application/x-subrip",
        _ => "application/octet-stream",
    }
    .to_owned()
}

/// Keeps only safe characters of a client-supplied file name.
pub fn clean_filename(name: &str) -> AppResult<String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let cleaned: String = base.chars().filter(|c| !c.is_control()).take(200).collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return Err(AppError::Validation("Dateiname fehlt".into()));
    }
    Ok(cleaned)
}

/// The bytes `start..end` (end exclusive) of an object as a body (HTTP range requests).
pub async fn get_range_body(store: &dyn ObjectStore, key: &str, start: u64, end: u64) -> AppResult<Body> {
    let options = object_store::GetOptions { range: Some(object_store::GetRange::Bounded(start..end)), ..Default::default() };
    Ok(Body::from_stream(store.get_opts(&Path::from(key), options).await?.into_stream()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_are_cleaned() {
        assert_eq!(clean_filename("C:\\Videos\\teaser.mp4").unwrap(), "teaser.mp4");
        assert_eq!(clean_filename("../../etc/passwd").unwrap(), "passwd");
        assert!(clean_filename("..").is_err());
    }

    #[test]
    fn content_type_guess() {
        assert_eq!(content_type_for("a.MOV", None), "video/quicktime");
        assert_eq!(content_type_for("a.mp4", Some("application/octet-stream")), "video/mp4");
        assert_eq!(content_type_for("a.bin", Some("video/mp4")), "video/mp4");
    }
}
