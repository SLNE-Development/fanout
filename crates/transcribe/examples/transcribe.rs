//! Developer tool:
//!
//! ```text
//! cargo run -p fanout-transcribe --release --example transcribe -- <models-dir> <model-id> [<media> [<ffmpeg>]]
//! ```
//!
//! Downloads the model if needed (with progress), then transcribes `<media>` (a 16 kHz WAV is read
//! directly; anything else goes through `<ffmpeg>`, default `ffmpeg`) and prints SRT.

use std::path::PathBuf;
use std::sync::Arc;

use fanout_transcribe::{
    TranscribeOptions, Transcriber, WhisperModel, decode_with_ffmpeg, download_model, pcm_from_wav,
    to_srt, transcribe_blocking,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().ok_or("models dir missing")?);
    let model = WhisperModel::from_id(&args.next().unwrap_or_else(|| "base".into()))?;
    let path = download_model(
        model,
        &dir,
        |p| eprint!("\r{:>5.1} %", p.downloaded as f64 * 100.0 / p.total as f64),
        None,
    )
    .await?;
    eprintln!("\nmodel: {}", path.display());

    let Some(media) = args.next().map(PathBuf::from) else {
        return Ok(());
    };
    let pcm = if media
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
    {
        pcm_from_wav(&std::fs::read(&media)?)?
    } else {
        let ffmpeg = PathBuf::from(args.next().unwrap_or_else(|| "ffmpeg".into()));
        decode_with_ffmpeg(&ffmpeg, &media, None).await?
    };
    let t = Arc::new(Transcriber::load(&path)?);
    let started = std::time::Instant::now();
    let out = transcribe_blocking(
        t,
        pcm,
        TranscribeOptions::default(),
        Some(Box::new(|p| eprint!("\r{p:>3} %"))),
        None,
    )
    .await?;
    eprintln!("\nlanguage {} in {:.1?}", out.language, started.elapsed());
    print!("{}", to_srt(&out, &Default::default()));
    Ok(())
}
