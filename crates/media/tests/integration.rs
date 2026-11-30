//! Integration tests against a real ffmpeg. They skip (pass with a note) when ffmpeg is missing.
//!
//! ffmpeg is looked up via `FANOUT_FFMPEG` (binary or directory), `FANOUT_MEDIA_DATA_DIR`
//! (`<dir>/bin`) and `PATH`. Set `FANOUT_MEDIA_TEST_DOWNLOAD=1` together with
//! `FANOUT_MEDIA_DATA_DIR` to also exercise the pinned download.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fanout_media::analysis::{self, AnalyzeOptions, ImageFormat};
use fanout_media::project::*;
use fanout_media::{CancellationToken, Ffmpeg, LocateOptions, MediaError, Preset, RenderOptions};

fn locate_options() -> LocateOptions {
    LocateOptions {
        configured: std::env::var_os("FANOUT_FFMPEG").map(PathBuf::from),
        data_dir: std::env::var_os("FANOUT_MEDIA_DATA_DIR").map(PathBuf::from),
    }
}

async fn ffmpeg() -> Option<Ffmpeg> {
    match Ffmpeg::locate(&locate_options()).await {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

async fn run(ff: &Ffmpeg, args: &[&str]) {
    let out = tokio::process::Command::new(&ff.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Fixtures {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixtures {
    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
    fn s(&self, name: &str) -> String {
        self.path(name).to_string_lossy().into_owned()
    }
}

/// 6 s clip: test pattern for 3 s then solid red (scene cut at 3 s); tone with a silent gap 3–5 s.
async fn fixtures(ff: &Ffmpeg) -> Fixtures {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let f = Fixtures { _dir: dir, root };
    run(
        ff,
        &[
            "-filter_complex",
            "testsrc2=s=640x360:r=30:d=3[a];color=c=red:s=640x360:r=30:d=3[b];[a][b]concat=n=2:v=1:a=0[v];\
             aevalsrc='if(between(t\\,3\\,5)\\,0\\,0.5*sin(2*PI*440*t))':s=48000:d=6[au]",
            "-map",
            "[v]",
            "-map",
            "[au]",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            &f.s("clip.mp4"),
        ],
    )
    .await;
    // Portrait clip without audio.
    run(
        ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=s=360x640:r=30:d=4",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            &f.s("portrait.mp4"),
        ],
    )
    .await;
    // 120 BPM click track, 10 s.
    run(
        ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "aevalsrc='0.8*sin(2*PI*1500*t)*exp(-200*mod(t\\,0.5))':s=44100:d=10",
            &f.s("clicks.wav"),
        ],
    )
    .await;
    run(
        ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=white:s=120x60",
            "-frames:v",
            "1",
            &f.s("logo.png"),
        ],
    )
    .await;
    let ass = "[Script Info]\nScriptType: v4.00+\nPlayResX: 1080\nPlayResY: 1920\n\n[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, OutlineColour, BackColour, Bold, Italic, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV\n\
Style: Default,Arial,72,&H00FFFFFF,&H00000000,&H00000000,0,0,1,4,0,2,40,40,200\n\n[Events]\n\
Format: Layer, Start, End, Style, Text\nDialogue: 0,0:00:00.50,0:00:02.00,Default,Hallo Welt\n";
    std::fs::write(f.path("subs.ass"), ass).unwrap();
    f
}

#[tokio::test]
async fn download_pinned_build() {
    if std::env::var("FANOUT_MEDIA_TEST_DOWNLOAD").as_deref() != Ok("1") {
        eprintln!("skipping: set FANOUT_MEDIA_TEST_DOWNLOAD=1 and FANOUT_MEDIA_DATA_DIR");
        return;
    }
    let data_dir = PathBuf::from(std::env::var_os("FANOUT_MEDIA_DATA_DIR").expect("data dir"));
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let progress: fanout_media::ProgressFn = Arc::new(move |_| {
        c.fetch_add(1, Ordering::Relaxed);
    });
    let bin = fanout_media::ffmpeg::download_ffmpeg(&data_dir, Some(progress), None)
        .await
        .unwrap();
    assert!(calls.load(Ordering::Relaxed) > 10);
    let ff = Ffmpeg::locate(&LocateOptions {
        configured: None,
        data_dir: Some(data_dir),
    })
    .await
    .unwrap();
    assert!(ff.ffmpeg.starts_with(&bin));
    assert!(ff.version.is_supported());
}

#[tokio::test]
async fn probe_and_analyse() {
    let Some(ff) = ffmpeg().await else { return };
    let f = fixtures(&ff).await;

    let info = fanout_media::probe(&ff, &f.path("clip.mp4"), None)
        .await
        .unwrap();
    assert!(
        (info.duration_ms as i64 - 6000).abs() < 150,
        "{}",
        info.duration_ms
    );
    let v = info.video.as_ref().unwrap();
    assert_eq!((v.display_width, v.display_height), (640, 360));
    assert!((v.fps.unwrap() - 30.0).abs() < 0.01);
    assert!(info.has_audio);
    let p = fanout_media::probe(&ff, &f.path("portrait.mp4"), None)
        .await
        .unwrap();
    assert!(!p.has_audio);
    let logo = fanout_media::probe(&ff, &f.path("logo.png"), None)
        .await
        .unwrap();
    assert!(logo.is_image);

    let a = analysis::analyze(
        &ff,
        &f.path("clip.mp4"),
        AnalyzeOptions::default(),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(
        a.silences.iter().any(|s| (s.start_ms as i64 - 3000).abs() < 200 && (s.end_ms as i64 - 5000).abs() < 200),
        "{:?}",
        a.silences
    );
    assert!(
        a.scenes.iter().any(|s| (s.at_ms as i64 - 3000).abs() < 100),
        "{:?}",
        a.scenes
    );
    let l = a.loudness.unwrap();
    assert!(
        l.integrated_lufs < -3.0 && l.integrated_lufs > -40.0,
        "{l:?}"
    );
    let env = a.energy.unwrap();
    assert!(env.mean(500, 2500) > env.mean(3200, 4800) + 0.5);
    assert!(!a.moments.is_empty());

    let pcm = analysis::decode_mono(
        &ff,
        &f.path("clicks.wav"),
        analysis::ANALYSIS_SAMPLE_RATE,
        None,
        None,
    )
    .await
    .unwrap();
    assert!((pcm.duration_ms() as i64 - 10_000).abs() < 50);
    let beats = analysis::analyze_beats(&pcm);
    assert!((beats.bpm - 120.0).abs() < 1.5, "{}", beats.bpm);
    assert!(beats.beats_ms.len() >= 17, "{:?}", beats.beats_ms);

    let err = analysis::decode_mono(&ff, &f.path("portrait.mp4"), 22_050, None, None).await;
    assert!(matches!(err, Err(MediaError::NoAudioStream(_))), "{err:?}");
}

#[tokio::test]
async fn frames_and_sharpness() {
    let Some(ff) = ffmpeg().await else { return };
    let f = fixtures(&ff).await;
    let clip = f.path("clip.mp4");
    let jpg = analysis::extract_frame(&ff, &clip, 1000, ImageFormat::Jpeg, Some(320), None)
        .await
        .unwrap();
    assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
    let png = analysis::extract_frame(&ff, &clip, 1000, ImageFormat::Png, None, None)
        .await
        .unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let pattern = analysis::sharpness_at(&ff, &clip, 1000, None)
        .await
        .unwrap();
    let flat = analysis::sharpness_at(&ff, &clip, 4500, None)
        .await
        .unwrap();
    assert!(
        pattern > 50.0 && flat < 5.0,
        "pattern {pattern} flat {flat}"
    );
}

fn clip(path: &str, in_ms: u64, out_ms: u64) -> Clip {
    Clip {
        id: String::new(),
        source: MediaSource::path(path),
        in_ms,
        out_ms,
        speed: 1.0,
        crop: vec![],
        zoom: vec![],
        volume: 1.0,
        transition_in: None,
    }
}

fn full_project(f: &Fixtures) -> Project {
    let mut p = Project::new(1080, 1920, 30.0);
    let mut a = clip(&f.s("clip.mp4"), 0, 2500);
    a.crop = vec![
        CropKeyframe {
            at_ms: 0,
            x: 0.0,
            y: 0.0,
            w: 0.31640625,
            h: 1.0,
        },
        CropKeyframe {
            at_ms: 2500,
            x: 0.68,
            y: 0.0,
            w: 0.31640625,
            h: 1.0,
        },
    ];
    a.zoom = vec![
        ZoomKeyframe {
            at_ms: 500,
            scale: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            easing: Easing::Smooth,
        },
        ZoomKeyframe {
            at_ms: 1500,
            scale: 1.4,
            center_x: 0.5,
            center_y: 0.4,
            easing: Easing::Smooth,
        },
    ];
    let mut b = clip(&f.s("portrait.mp4"), 0, 3000);
    b.speed = 1.5;
    b.transition_in = Some(Transition {
        kind: TransitionKind::Crossfade,
        duration_ms: 400,
    });
    p.video = vec![a, b];
    p.overlays.push(Overlay {
        id: "t".into(),
        kind: OverlayKind::Text,
        source: None,
        start_ms: 200,
        end_ms: 1800,
        in_ms: 0,
        rect: Rect {
            x: 0.05,
            y: 0.1,
            w: 0.9,
            h: 0.1,
        },
        opacity: 1.0,
        text: Some(TextStyle {
            text: "Fanout: Test, 100% \"quoted\" 'single'".into(),
            font_size: 64,
            color: "#FFFFFF".into(),
            font_file: None,
            box_color: Some("#00000099".into()),
            align: TextAlign::Center,
        }),
        fade_ms: 200,
        ken_burns: false,
    });
    p.overlays.push(Overlay {
        id: "b".into(),
        kind: OverlayKind::Broll,
        source: Some(MediaSource::path(f.s("clip.mp4"))),
        start_ms: 1000,
        end_ms: 2000,
        in_ms: 3200,
        rect: Rect {
            x: 0.6,
            y: 0.6,
            w: 0.35,
            h: 0.2,
        },
        opacity: 0.9,
        text: None,
        fade_ms: 0,
        ken_burns: false,
    });
    p.overlays.push(Overlay {
        id: "i".into(),
        kind: OverlayKind::Image,
        source: Some(MediaSource::path(f.s("logo.png"))),
        start_ms: 0,
        end_ms: 1000,
        in_ms: 0,
        rect: Rect {
            x: 0.0,
            y: 0.8,
            w: 0.3,
            h: 0.1,
        },
        opacity: 0.7,
        text: None,
        fade_ms: 100,
        ken_burns: false,
    });
    p.audio.push(AudioTrack {
        id: "m".into(),
        source: MediaSource::path(f.s("clicks.wav")),
        role: AudioRole::Music,
        start_ms: 300,
        in_ms: 0,
        out_ms: 8000,
        gain_db: -8.0,
        duck: true,
        fade_in_ms: 300,
        fade_out_ms: 500,
    });
    p.watermark = Some(Watermark {
        source: MediaSource::path(f.s("logo.png")),
        position: Corner::BottomRight,
        opacity: 0.6,
        size: 0.12,
        margin: 0.03,
    });
    p.intro = Some(ClipRef {
        source: MediaSource::path(f.s("portrait.mp4")),
        in_ms: 0,
        out_ms: Some(800),
    });
    p.subtitles = Some(Subtitles {
        cues: vec![],
        style: SubtitleStyle::default(),
        burn_in: true,
        ..Default::default()
    });
    p.audio_fx = AudioFx {
        loudness_lufs: Some(-14.0),
        denoise: true,
        dereverb: true,
    };
    p
}

#[tokio::test]
async fn render_full_project() {
    let Some(ff) = ffmpeg().await else { return };
    let f = fixtures(&ff).await;
    let project = full_project(&f);
    project.validate().unwrap();

    let events = Arc::new(Mutex::new(Vec::new()));
    let e = events.clone();
    let progress: fanout_media::ProgressFn = Arc::new(move |p| e.lock().unwrap().push(p));
    let mut opts = RenderOptions::new(f.path("out/shorts.mp4"), Preset::Shorts);
    opts.subtitles_ass = Some(f.path("subs.ass"));
    let report = fanout_media::render(&ff, &project, &opts, Some(progress), None)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    // intro 800 + 2500 + 2000 (3000 / 1.5) - 400 crossfade
    assert_eq!(report.duration_ms, 4900);
    assert!(report.measured_loudness.is_some());
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    let out = fanout_media::probe(&ff, &f.path("out/shorts.mp4"), None)
        .await
        .unwrap();
    let v = out.video.unwrap();
    assert_eq!((v.width, v.height), (1080, 1920));
    assert!(
        (out.duration_ms as i64 - 4900).abs() < 150,
        "{}",
        out.duration_ms
    );
    assert!(out.has_audio);
    let loud = analysis::measure_loudness(&ff, &f.path("out/shorts.mp4"), None)
        .await
        .unwrap();
    assert!((loud.integrated_lufs + 14.0).abs() < 2.0, "{loud:?}");

    // Keep the result for manual inspection.
    if let Some(dir) = std::env::var_os("FANOUT_MEDIA_TEST_OUT") {
        std::fs::copy(f.path("out/shorts.mp4"), Path::new(&dir).join("shorts.mp4")).unwrap();
    }

    let ev = events.lock().unwrap();
    assert!(ev.iter().any(|p| p.stage == fanout_media::Stage::Measure));
    assert!(ev.windows(2).all(|w| w[1].fraction + 1e-9 >= w[0].fraction));
    assert!((ev.last().unwrap().fraction - 1.0).abs() < 1e-9);
}

#[tokio::test]
async fn preview_and_youtube_presets() {
    let Some(ff) = ffmpeg().await else { return };
    let f = fixtures(&ff).await;
    let mut p = Project::new(1280, 720, 30.0);
    p.video.push(clip(&f.s("clip.mp4"), 500, 2500));
    p.video.push(clip(&f.s("portrait.mp4"), 0, 1000));
    let preview = fanout_media::render_preview(&ff, &p, f.path("preview.mp4"), None, None, None)
        .await
        .unwrap();
    assert_eq!((preview.width, preview.height), (640, 360));
    let info = fanout_media::probe(&ff, &f.path("preview.mp4"), None)
        .await
        .unwrap();
    assert_eq!(info.video.unwrap().width, 640);
    assert!((info.duration_ms as i64 - 3000).abs() < 150);

    let yt = fanout_media::render(
        &ff,
        &p,
        &RenderOptions::new(f.path("yt.mp4"), Preset::Youtube),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!((yt.width, yt.height), (1280, 720));
}

#[tokio::test]
async fn cancel_kills_render_and_removes_output() {
    let Some(ff) = ffmpeg().await else { return };
    let f = fixtures(&ff).await;
    let mut p = Project::new(1080, 1920, 30.0);
    for _ in 0..6 {
        p.video.push(clip(&f.s("clip.mp4"), 0, 6000));
    }
    let token = CancellationToken::new();
    let t = token.clone();
    let out = f.path("cancelled.mp4");
    let started = Arc::new(AtomicUsize::new(0));
    let s = started.clone();
    let progress: fanout_media::ProgressFn = Arc::new(move |pr| {
        if pr.stage == fanout_media::Stage::Render {
            s.fetch_add(1, Ordering::Relaxed);
            t.cancel();
        }
    });
    let opts = RenderOptions::new(&out, Preset::Master);
    let res = fanout_media::render(&ff, &p, &opts, Some(progress), Some(&token)).await;
    assert!(matches!(res, Err(MediaError::Cancelled)), "{res:?}");
    assert!(started.load(Ordering::Relaxed) > 0);
    // Give Windows a moment to release the file handle of the killed process.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!Path::new(&out).exists());
}

#[tokio::test]
async fn invalid_project_is_rejected_before_ffmpeg() {
    let Some(ff) = ffmpeg().await else { return };
    let p = Project::new(1080, 1920, 30.0);
    let res = fanout_media::render(
        &ff,
        &p,
        &RenderOptions::new("never.mp4", Preset::Preview),
        None,
        None,
    )
    .await;
    assert!(matches!(res, Err(MediaError::InvalidProject(_))));
}

#[tokio::test]
async fn restricted_policy_limits_sources_to_roots() {
    let Some(ff) = ffmpeg().await else { return };
    let f = fixtures(&ff).await;
    let mut p = Project::new(640, 360, 30.0);
    p.video.push(clip(&f.s("clip.mp4"), 0, 1000));

    let elsewhere = tempfile::tempdir().unwrap();
    let mut opts = RenderOptions::new(f.path("restricted.mp4"), Preset::Preview);
    opts.policy = fanout_media::SourcePolicy::restricted([elsewhere.path().to_path_buf()]);
    match fanout_media::render(&ff, &p, &opts, None, None).await {
        Err(MediaError::InvalidProject(e)) => assert_eq!(e[0].path, "video[0].source"),
        other => panic!("{other:?}"),
    }
    assert!(!f.path("restricted.mp4").exists());

    opts.policy = fanout_media::SourcePolicy::restricted([f.root.clone()]);
    fanout_media::render(&ff, &p, &opts, None, None)
        .await
        .unwrap();
}
