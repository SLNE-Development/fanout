//! Runs real whisper inference. Skipped unless `FANOUT_WHISPER_MODEL` points to a ggml model file.
//!
//! Optional: `FANOUT_WHISPER_WAV` (16 kHz WAV with speech) and `FANOUT_WHISPER_EXPECT` (a word that must
//! appear in the transcript, case-insensitive).

use std::path::PathBuf;

use fanout_transcribe::{
    CancelToken, KaraokeMode, SubtitleStyle, TranscribeError, TranscribeOptions, Transcriber,
    pcm_from_wav, suggest_cuts, to_ass, to_srt,
};

fn model() -> Option<Transcriber> {
    let Some(path) = std::env::var_os("FANOUT_WHISPER_MODEL").map(PathBuf::from) else {
        eprintln!("skipped: FANOUT_WHISPER_MODEL not set");
        return None;
    };
    Some(Transcriber::load(&path).expect("model loads"))
}

#[test]
fn silence_and_cancellation() {
    let Some(t) = model() else { return };
    let silence = vec![0.0f32; 16_000];
    let out = t
        .transcribe(&silence, &TranscribeOptions::default(), None, None)
        .unwrap();
    assert_eq!(out.language, "de");

    let cancel = CancelToken::new();
    cancel.cancel();
    let err = t
        .transcribe(&silence, &TranscribeOptions::default(), None, Some(cancel))
        .unwrap_err();
    assert!(matches!(err, TranscribeError::Cancelled));
}

#[test]
fn speech_has_word_timestamps() {
    let Some(t) = model() else { return };
    let Some(wav) = std::env::var_os("FANOUT_WHISPER_WAV") else {
        eprintln!("skipped: FANOUT_WHISPER_WAV not set");
        return;
    };
    let pcm = pcm_from_wav(&std::fs::read(wav).unwrap()).unwrap();
    // No panics inside the callback: it runs inside whisper.cpp (FFI).
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_cb = seen.clone();
    let progress = Box::new(move |p: u8| seen_cb.lock().unwrap().push(p));
    let out = t
        .transcribe(&pcm, &TranscribeOptions::default(), Some(progress), None)
        .unwrap();
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen.windows(2).all(|p| p[0] <= p[1]),
        "progress ascending: {seen:?}"
    );
    let words: Vec<_> = out.words().collect();
    assert!(!words.is_empty());
    for pair in words.windows(2) {
        assert!(pair[0].start_ms <= pair[1].start_ms, "words ordered");
    }
    for w in &words {
        assert!(w.start_ms <= w.end_ms);
        assert!((0.0..=1.0).contains(&w.prob));
    }
    if let Ok(expect) = std::env::var("FANOUT_WHISPER_EXPECT") {
        let text = out.plain_text().to_lowercase();
        assert!(
            text.contains(&expect.to_lowercase()),
            "{text:?} contains {expect:?}"
        );
    }
    println!("{}", to_srt(&out, &Default::default()));
    let style = SubtitleStyle {
        karaoke: KaraokeMode::WordHighlight,
        ..Default::default()
    };
    println!("{}", to_ass(&out, &style, 1080, 1920));
    println!("{:?}", suggest_cuts(&out, &Default::default()));
}
