//! Upload helpers: the Hub stores duration and size with each media file, which the Studio sends as
//! query parameters. The CLI probes them with ffmpeg when it is available (best effort).

use std::path::Path;

use crate::local::Ctx;

/// `duration_ms`, `width`, `height` for `POST /api/media` / `/api/assets`. Empty when ffmpeg is missing
/// or the file cannot be probed.
pub async fn media_query(ctx: &Ctx, path: &Path) -> Vec<(&'static str, String)> {
    let Ok(ff) = ctx.ffmpeg().await else {
        return Vec::new();
    };
    let Ok(info) = fanout_media::probe(&ff, path, None).await else {
        return Vec::new();
    };
    let mut q = Vec::new();
    if info.duration_ms > 0 && !info.is_image {
        q.push(("duration_ms", info.duration_ms.to_string()));
    }
    if let Some(v) = &info.video {
        q.push(("width", v.display_width.to_string()));
        q.push(("height", v.display_height.to_string()));
    }
    q
}

/// Progress line on stderr: `\r  42 % (12,3 / 29,0 MB)`.
pub fn progress_line(label: &str, sent: u64, total: u64) {
    use std::io::Write;
    let pct = (sent * 100).checked_div(total).unwrap_or(100);
    let mb = |b: u64| format!("{:.1}", b as f64 / 1_000_000.0).replace('.', ",");
    let mut err = std::io::stderr();
    let _ = write!(
        err,
        "\r{label} {pct:>3} % ({} / {} MB)   ",
        mb(sent),
        mb(total)
    );
    if sent >= total {
        let _ = writeln!(err);
    }
    let _ = err.flush();
}
