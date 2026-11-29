//! Pure filtergraph generation: Project + source facts → ffmpeg inputs and `filter_complex`.
//!
//! Timeline semantics: overlay, audio-track, subtitle and marker times are relative to the start
//! of the main timeline (the first clip). Intro and outro are joined around the finished main part
//! with hard cuts, so they carry no overlays, music, subtitles or watermark.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::analysis::Loudness;
use crate::error::{MediaError, Result};
use crate::project::{
    AudioRole, Clip, ClipRef, Corner, CropKeyframe, Easing, OverlayKind, Project, TextAlign,
    TransitionKind, ZoomKeyframe, parse_color,
};

use super::presets::EncodeSettings;

/// What the renderer learned about a source by probing it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceFacts {
    pub duration_ms: u64,
    pub has_audio: bool,
    pub has_video: bool,
    pub is_image: bool,
    pub width: u32,
    pub height: u32,
}

/// Facts keyed by local path (as written in the project).
pub type Facts = HashMap<String, SourceFacts>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoudnormStage {
    /// No loudness normalisation.
    Off,
    /// First pass: print measurement JSON (graph is audio-only).
    Measure { target: f32 },
    /// Second pass with measured values (linear normalisation).
    Apply { target: f32, measured: Loudness },
    /// One-pass dynamic normalisation (preview).
    Dynamic { target: f32 },
}

#[derive(Debug, Clone)]
pub struct GraphOptions<'a> {
    pub settings: &'a EncodeSettings,
    pub subtitles_ass: Option<&'a Path>,
    /// Directory for helper files (drawtext text files).
    pub work_dir: &'a Path,
    /// Font for text overlays without their own `font_file`.
    pub default_font: Option<&'a Path>,
    pub loudnorm: LoudnormStage,
    /// Build only the audio part (loudness measurement pass).
    pub audio_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Input {
    /// Options placed before `-i` (seek, duration, loop).
    pub pre_args: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub inputs: Vec<Input>,
    pub filter: String,
    /// `[vout]`, absent in audio-only mode.
    pub video_out: Option<String>,
    pub audio_out: String,
    /// Total output length including intro/outro.
    pub duration_ms: u64,
    /// Helper files to write before running ffmpeg.
    pub files: Vec<(PathBuf, String)>,
    /// Non-fatal problems (e.g. subtitles requested but no ASS file given).
    pub notes: Vec<String>,
}

/// Seconds with millisecond precision, e.g. `1.5`, `0.04`.
pub fn secs(ms: u64) -> String {
    num(ms as f64 / 1000.0)
}

/// Compact decimal: up to 4 fractional digits, trailing zeros removed.
pub fn num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

/// Escapes a value for use as a filter option inside `filter_complex`: first the option level
/// (`\ ' :`), then the graph level (`\ ' [ ] , ;`). Backslashes in paths become `/`.
pub fn fv(value: &str) -> String {
    let opt: String = value
        .chars()
        .flat_map(|c| match c {
            '\\' | '\'' | ':' => vec!['\\', c],
            _ => vec![c],
        })
        .collect();
    opt.chars()
        .flat_map(|c| match c {
            '\\' | '\'' | '[' | ']' | ',' | ';' => vec!['\\', c],
            _ => vec![c],
        })
        .collect()
}

/// Same as [`fv`] for file paths (normalises separators first).
pub fn fpath(path: &Path) -> String {
    fv(&path.to_string_lossy().replace('\\', "/"))
}

fn even(v: f64) -> u32 {
    ((v / 2.0).round() as u32 * 2).max(2)
}

fn ease(e: Easing, p: &str) -> String {
    match e {
        Easing::Linear => p.to_string(),
        Easing::Smooth => format!("({p})*({p})*(3-2*({p}))"),
        Easing::Hold => "0".to_string(),
    }
}

/// Ken Burns move for a still image that already covers `w`x`h`: zoom 1 → 1.12 over `dur_ms` with a slow
/// horizontal pan (direction alternates with `index` so consecutive images do not all drift the same way).
fn ken_burns(w: u32, h: u32, dur_ms: u64, fps: f64, index: usize) -> String {
    let frames = ((dur_ms as f64 / 1000.0) * fps).round().max(1.0);
    let p = format!("min(1,on/{})", num(frames));
    let (x0, x1) = if index.is_multiple_of(2) {
        (0.44, 0.56)
    } else {
        (0.56, 0.44)
    };
    let z = format!("1+0.12*{p}");
    let cx = format!("{}+{}*{p}", num(x0), num(x1 - x0));
    let x = format!("clip(iw*({cx})-iw/zoom/2,0,iw-iw/zoom)");
    let y = "(ih-ih/zoom)/2".to_string();
    // Upscale first: zoompan positions on whole pixels, 2x halves the jitter.
    format!(
        "scale={}:{},zoompan=z={}:x={}:y={}:d=1:s={w}x{h}:fps={}",
        w * 2,
        h * 2,
        fv(&z),
        fv(&x),
        fv(&y),
        num(fps)
    )
}

/// Piecewise expression over keyframes `(time_s, value, easing_into_this_key)` in variable `var`.
/// Constant before the first and after the last keyframe.
pub fn keyframe_expr(var: &str, keys: &[(f64, f64, Easing)]) -> String {
    match keys.len() {
        0 => "0".into(),
        1 => num(keys[0].1),
        _ => {
            let last = keys.last().expect("non-empty").1;
            let mut expr = num(last);
            for w in keys.windows(2).rev() {
                let (t0, v0, _) = w[0];
                let (t1, v1, e) = w[1];
                let seg = if (t1 - t0).abs() < 1e-6 || (v1 - v0).abs() < 1e-9 {
                    num(v0)
                } else {
                    let p = format!("({var}-{})/{}", num(t0), num(t1 - t0));
                    format!("{}+{}*{}", num(v0), num(v1 - v0), ease(e, &p))
                };
                expr = format!("if(lt({var},{}),{seg},{expr})", num(t1));
            }
            format!("if(lt({var},{}),{},{expr})", num(keys[0].0), num(keys[0].1))
        }
    }
}

fn atempo_chain(speed: f64) -> String {
    if (speed - 1.0).abs() < 1e-6 {
        return String::new();
    }
    let mut s = speed;
    let mut parts = Vec::new();
    while s > 2.0 {
        parts.push("atempo=2".to_string());
        s /= 2.0;
    }
    while s < 0.5 {
        parts.push("atempo=0.5".to_string());
        s /= 0.5;
    }
    parts.push(format!("atempo={}", num(s)));
    format!(",{}", parts.join(","))
}

/// One piece of the timeline after resolving facts.
struct Segment<'a> {
    path: &'a str,
    facts: SourceFacts,
    in_ms: u64,
    src_len_ms: u64,
    speed: f64,
    volume: f32,
    crop: &'a [CropKeyframe],
    zoom: &'a [ZoomKeyframe],
    crossfade_ms: u64,
}

impl Segment<'_> {
    fn out_ms(&self) -> u64 {
        (self.src_len_ms as f64 / self.speed).round() as u64
    }
}

struct Builder<'a> {
    opts: &'a GraphOptions<'a>,
    inputs: Vec<Input>,
    chains: Vec<String>,
    files: Vec<(PathBuf, String)>,
    notes: Vec<String>,
    n: usize,
    w: u32,
    h: u32,
    fps: f64,
}

impl<'a> Builder<'a> {
    fn label(&mut self, prefix: &str) -> String {
        self.n += 1;
        format!("[{prefix}{}]", self.n)
    }

    fn input(&mut self, pre: Vec<String>, path: &str) -> usize {
        self.inputs.push(Input {
            pre_args: pre,
            path: path.to_string(),
        });
        self.inputs.len() - 1
    }

    fn chain(&mut self, s: String) {
        self.chains.push(s);
    }

    fn cover(&self) -> String {
        format!(
            "scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}",
            w = self.w,
            h = self.h
        )
    }

    /// Frames between two timeline positions. Segments are cut to whole frames from their *cumulative*
    /// timeline position, so per-clip rounding never adds up (A/V drift, cuts drifting off the beat).
    fn frames_between(&self, start_ms: u64, end_ms: u64) -> u64 {
        let f = |ms: u64| (ms as f64 * self.fps / 1000.0).round() as u64;
        f(end_ms).saturating_sub(f(start_ms)).max(1)
    }

    /// Video and audio labels for a segment; the video is `frames` long.
    fn segment(&mut self, seg: &Segment, frames: u64) -> (Option<String>, String) {
        let src_s = secs(seg.src_len_ms);
        // The audio is exactly as long as the video frames: `concat` starts each segment after its longest
        // stream, so any difference opens gaps that `-r` fills with duplicated frames (or silence).
        let samples = (frames as f64 * 48_000.0 / self.fps).round() as u64;
        let a_end = format!("end_sample={samples}");
        let pre = if seg.facts.is_image {
            vec![
                "-loop".into(),
                "1".into(),
                "-framerate".into(),
                num(self.fps),
                "-t".into(),
                src_s.clone(),
            ]
        } else {
            vec!["-ss".into(), secs(seg.in_ms), "-t".into(), src_s.clone()]
        };
        let k = self.input(pre, seg.path);

        let video = if self.opts.audio_only {
            None
        } else {
            let mut f = vec![
                format!("[{k}:v]setpts=PTS-STARTPTS"),
                format!("fps={}", num(self.fps)),
            ];
            if let Some(first) = seg.crop.first() {
                let t0 = seg.in_ms as f64;
                let xs: Vec<_> = seg
                    .crop
                    .iter()
                    .map(|c| ((c.at_ms as f64 - t0) / 1000.0, c.x, Easing::Smooth))
                    .collect();
                let ys: Vec<_> = seg
                    .crop
                    .iter()
                    .map(|c| ((c.at_ms as f64 - t0) / 1000.0, c.y, Easing::Smooth))
                    .collect();
                let x = format!("clip(iw*({}),0,iw-ow)", keyframe_expr("t", &xs));
                let y = format!("clip(ih*({}),0,ih-oh)", keyframe_expr("t", &ys));
                f.push(format!(
                    "crop=w=trunc(iw*{}/2)*2:h=trunc(ih*{}/2)*2:x={}:y={}",
                    num(first.w),
                    num(first.h),
                    fv(&x),
                    fv(&y)
                ));
            }
            f.push(self.cover());
            if !seg.zoom.is_empty() {
                let t0 = seg.in_ms as f64;
                let pts = |sel: fn(&ZoomKeyframe) -> f64| -> Vec<(f64, f64, Easing)> {
                    seg.zoom
                        .iter()
                        .map(|z| ((z.at_ms as f64 - t0) / 1000.0, sel(z), z.easing))
                        .collect()
                };
                let z = keyframe_expr("it", &pts(|z| z.scale));
                let cx = keyframe_expr("it", &pts(|z| z.center_x));
                let cy = keyframe_expr("it", &pts(|z| z.center_y));
                let x = format!("clip(iw*({cx})-iw/zoom/2,0,iw-iw/zoom)");
                let y = format!("clip(ih*({cy})-ih/zoom/2,0,ih-ih/zoom)");
                // Upscale first: zoompan positions on whole pixels, 2x halves the jitter.
                f.push(format!("scale={}:{}", self.w * 2, self.h * 2));
                f.push(format!(
                    "zoompan=z={}:x={}:y={}:d=1:s={}x{}:fps={}",
                    fv(&z),
                    fv(&x),
                    fv(&y),
                    self.w,
                    self.h,
                    num(self.fps)
                ));
            }
            if (seg.speed - 1.0).abs() > 1e-6 {
                f.push(format!("setpts=PTS/{}", num(seg.speed)));
                f.push(format!("fps={}", num(self.fps)));
            }
            f.push("format=yuv420p".into());
            f.push("setsar=1".into());
            // `trim=duration` keeps every frame that *starts* before the end, i.e. rounds each clip up to
            // whole frames: with many short clips the picture fell behind the (exact) audio, music and
            // subtitles – 78 ms after 8 cuts at 30 fps.
            f.push(format!("trim=end_frame={frames}"));
            let l = self.label("v");
            self.chain(format!("{}{l}", f.join(",")));
            Some(l)
        };

        let al = self.label("a");
        if seg.facts.has_audio {
            self.chain(format!(
                "[{k}:a]asetpts=PTS-STARTPTS,aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo{},volume={},apad,atrim={a_end}{al}",
                atempo_chain(seg.speed),
                num(seg.volume as f64)
            ));
        } else {
            self.chain(format!("anullsrc=r=48000:cl=stereo,atrim={a_end}{al}"));
        }
        (video, al)
    }

    /// Joins segments with cuts / crossfades. Returns (video, audio, length_ms).
    fn join(
        &mut self,
        parts: Vec<(Option<String>, String, u64, u64)>,
    ) -> (Option<String>, String, u64) {
        let mut it = parts.into_iter();
        let (mut v, mut a, mut len, _) = it.next().expect("at least one segment");
        for (vi, ai, li, xf) in it {
            // Never fade longer than half of either neighbour (keeps offsets non-negative).
            let xf = xf.min(len / 2).min(li / 2);
            if xf > 0 {
                let d = secs(xf);
                if let (Some(pv), Some(cv)) = (&v, &vi) {
                    let l = self.label("v");
                    self.chain(format!(
                        "{pv}{cv}xfade=transition=fade:duration={d}:offset={}{l}",
                        secs(len.saturating_sub(xf))
                    ));
                    v = Some(l);
                }
                let la = self.label("a");
                self.chain(format!("{a}{ai}acrossfade=d={d}:c1=tri:c2=tri{la}"));
                a = la;
                len = len.saturating_add(li).saturating_sub(xf);
            } else {
                match (&v, &vi) {
                    (Some(pv), Some(cv)) => {
                        let (lv, la) = (self.label("v"), self.label("a"));
                        self.chain(format!("{pv}{a}{cv}{ai}concat=n=2:v=1:a=1{lv}{la}"));
                        v = Some(lv);
                        a = la;
                    }
                    _ => {
                        let la = self.label("a");
                        self.chain(format!("{a}{ai}concat=n=2:v=0:a=1{la}"));
                        a = la;
                    }
                }
                len += li;
            }
        }
        (v, a, len)
    }

    fn mix(&mut self, inputs: &[String], duration: &str) -> String {
        if inputs.len() == 1 {
            return inputs[0].clone();
        }
        let l = self.label("a");
        self.chain(format!(
            "{}amix=inputs={}:normalize=0:duration={duration}:dropout_transition=0{l}",
            inputs.join(""),
            inputs.len()
        ));
        l
    }
}

fn facts_for<'f>(facts: &'f Facts, path: &str) -> Result<&'f SourceFacts> {
    facts
        .get(path)
        .ok_or_else(|| MediaError::UnresolvedSource(path.to_string()))
}

fn local(source: &crate::project::MediaSource) -> Result<&str> {
    source
        .local_path()
        .ok_or_else(|| MediaError::UnresolvedSource(source.to_string()))
}

/// Rejects ranges that start at or after the end of a (non-image) source.
fn check_in_source(at: &str, in_ms: u64, f: &SourceFacts) -> Result<()> {
    if !f.is_image && f.duration_ms > 0 && in_ms >= f.duration_ms {
        return Err(MediaError::InvalidProject(vec![
            crate::project::ValidationError {
                path: at.to_string(),
                kind: crate::project::ValidationErrorKind::OutsideSource {
                    in_ms,
                    duration_ms: f.duration_ms,
                },
            },
        ]));
    }
    Ok(())
}

fn clip_segment<'p>(clip: &'p Clip, facts: &Facts, index: usize) -> Result<Segment<'p>> {
    let first = index == 0;
    let path = local(&clip.source)?;
    let f = *facts_for(facts, path)?;
    if !f.has_video {
        return Err(MediaError::NoVideoStream(PathBuf::from(path)));
    }
    check_in_source(&format!("video[{index}]"), clip.in_ms, &f)?;
    let out = if f.is_image || f.duration_ms == 0 {
        clip.out_ms
    } else {
        clip.out_ms.min(f.duration_ms)
    };
    let crossfade_ms = match clip.transition_in {
        Some(t) if !first && t.kind == TransitionKind::Crossfade => t.duration_ms,
        _ => 0,
    };
    Ok(Segment {
        path,
        facts: f,
        in_ms: clip.in_ms,
        src_len_ms: out.saturating_sub(clip.in_ms).max(1),
        speed: clip.speed,
        volume: clip.volume,
        crop: &clip.crop,
        zoom: &clip.zoom,
        crossfade_ms,
    })
}

fn ref_segment<'p>(r: &'p ClipRef, facts: &Facts, at: &str) -> Result<Segment<'p>> {
    let path = local(&r.source)?;
    let f = *facts_for(facts, path)?;
    if !f.has_video {
        return Err(MediaError::NoVideoStream(PathBuf::from(path)));
    }
    check_in_source(at, r.in_ms, &f)?;
    let end = r.out_ms.unwrap_or(f.duration_ms);
    let end = if f.is_image {
        end.max(r.in_ms.saturating_add(1))
    } else {
        end.min(f.duration_ms.max(r.in_ms.saturating_add(1)))
    };
    Ok(Segment {
        path,
        facts: f,
        in_ms: r.in_ms,
        src_len_ms: end.saturating_sub(r.in_ms).max(1),
        speed: 1.0,
        volume: 1.0,
        crop: &[],
        zoom: &[],
        crossfade_ms: 0,
    })
}

fn color_arg(c: &str, alpha_mul: f32) -> String {
    let (r, g, b, a) = parse_color(c).unwrap_or((255, 255, 255, 255));
    let alpha = (a as f32 / 255.0) * alpha_mul;
    format!("0x{r:02X}{g:02X}{b:02X}@{}", num(alpha as f64))
}

/// Builds the ffmpeg inputs and filter graph. The project must be validated and resolved.
pub fn build(project: &Project, facts: &Facts, opts: &GraphOptions) -> Result<Plan> {
    let s = opts.settings;
    let mut b = Builder {
        opts,
        inputs: Vec::new(),
        chains: Vec::new(),
        files: Vec::new(),
        notes: Vec::new(),
        n: 0,
        w: s.work_width,
        h: s.work_height,
        fps: s.fps,
    };
    // Scale factor between project canvas and working resolution (preview).
    let px = b.w as f64 / project.canvas.width.max(1) as f64;

    // --- main timeline -------------------------------------------------------------------------
    let mut parts = Vec::new();
    let mut cursor = 0u64;
    for (i, clip) in project.video.iter().enumerate() {
        let seg = clip_segment(clip, facts, i)?;
        let len = seg.out_ms();
        // Same overlap rule as `join`.
        let xf = if i == 0 {
            0
        } else {
            seg.crossfade_ms.min(cursor / 2).min(len / 2)
        };
        let start = cursor - xf;
        let frames = b.frames_between(start, start + len);
        cursor = start + len;
        let (v, a) = b.segment(&seg, frames);
        parts.push((v, a, len, seg.crossfade_ms));
    }
    if parts.is_empty() {
        return Err(MediaError::InvalidProject(vec![
            crate::project::ValidationError {
                path: "video".into(),
                kind: crate::project::ValidationErrorKind::EmptyTimeline,
            },
        ]));
    }
    let (mut v, main_audio, main_ms) = b.join(parts);
    let main_s = secs(main_ms);

    // --- overlays --------------------------------------------------------------------------------
    if !opts.audio_only {
        let mut base = v.clone().expect("video in full mode");
        for (i, o) in project.overlays.iter().enumerate() {
            if o.start_ms >= main_ms {
                continue;
            }
            let end = o.end_ms.min(main_ms);
            let dur = end - o.start_ms;
            let (rx, ry) = (
                (o.rect.x * b.w as f64).round() as i64,
                (o.rect.y * b.h as f64).round() as i64,
            );
            let (rw, rh) = (even(o.rect.w * b.w as f64), even(o.rect.h * b.h as f64));
            let enable = fv(&format!("between(t,{},{})", secs(o.start_ms), secs(end)));
            let fade = (o.fade_ms > 0).then(|| secs(o.fade_ms));
            match o.kind {
                OverlayKind::Text => {
                    let Some(t) = &o.text else { continue };
                    let font = t.font_file.as_deref().map(Path::new).or(opts.default_font);
                    let wanted = ((t.font_size as f64) * px).round().max(4.0);
                    // Wrap into the box (drawtext never wraps); keep a little room for the box border.
                    let measure = super::text::Measure::new(font);
                    let (fit, lines) =
                        super::text::layout(&t.text, wanted, rw as f64 * 0.94, rh as f64, &measure);
                    let size = fit.round().max(4.0) as u32;
                    let line_h = (size as f64 * super::text::LINE_HEIGHT).round() as i64;
                    let alpha = match &fade {
                        Some(fd) => format!(
                            "{}*min(1,min((t-{})/{fd},({}-t)/{fd}))",
                            num(o.opacity as f64),
                            secs(o.start_ms),
                            secs(end)
                        ),
                        None => num(o.opacity as f64),
                    };
                    // One drawtext per line, each aligned on its own width.
                    for (li, line) in lines.iter().enumerate() {
                        let file = if li == 0 {
                            opts.work_dir.join(format!("text_{i}.txt"))
                        } else {
                            opts.work_dir.join(format!("text_{i}_{li}.txt"))
                        };
                        b.files.push((file.clone(), line.clone()));
                        let x = match t.align {
                            TextAlign::Left => format!("{rx}"),
                            TextAlign::Center => format!("{rx}+({rw}-text_w)/2"),
                            TextAlign::Right => format!("{rx}+{rw}-text_w"),
                        };
                        let y = if lines.len() == 1 {
                            format!("{ry}+({rh}-text_h)/2")
                        } else {
                            let block = line_h * lines.len() as i64;
                            format!("{}", ry + (rh as i64 - block) / 2 + li as i64 * line_h)
                        };
                        let mut f = format!(
                            "drawtext=textfile={}:expansion=none:fontsize={size}:fontcolor={}:x={}:y={}:enable={enable}",
                            fpath(&file),
                            color_arg(&t.color, 1.0),
                            fv(&x),
                            fv(&y)
                        );
                        if let Some(font) = font {
                            f.push_str(&format!(":fontfile={}", fpath(font)));
                        }
                        if let Some(bc) = &t.box_color {
                            f.push_str(&format!(
                                ":box=1:boxcolor={}:boxborderw={}",
                                color_arg(bc, 1.0),
                                (size / 4).max(2)
                            ));
                        }
                        f.push_str(&format!(":alpha={}", fv(&alpha)));
                        let l = b.label("v");
                        b.chain(format!("{base}{f}{l}"));
                        base = l;
                    }
                }
                OverlayKind::Image | OverlayKind::Video | OverlayKind::Broll => {
                    let Some(src) = &o.source else { continue };
                    let path = local(src)?;
                    let f = *facts_for(facts, path)?;
                    let still = f.is_image || o.kind == OverlayKind::Image;
                    if !still {
                        check_in_source(&format!("overlays[{i}]"), o.in_ms, &f)?;
                    }
                    let pre = if still {
                        vec![
                            "-loop".into(),
                            "1".into(),
                            "-framerate".into(),
                            num(b.fps),
                            "-t".into(),
                            secs(dur),
                        ]
                    } else {
                        vec!["-ss".into(), secs(o.in_ms), "-t".into(), secs(dur)]
                    };
                    let k = b.input(pre, path);
                    let fit = if o.kind == OverlayKind::Image {
                        format!("scale={rw}:{rh}:force_original_aspect_ratio=decrease")
                    } else {
                        format!(
                            "scale={rw}:{rh}:force_original_aspect_ratio=increase,crop={rw}:{rh}"
                        )
                    };
                    let mut chain = vec![
                        format!("[{k}:v]setpts=PTS-STARTPTS"),
                        format!("fps={}", num(b.fps)),
                        fit,
                    ];
                    if o.ken_burns && still && o.kind != OverlayKind::Image {
                        chain.push(ken_burns(rw, rh, dur, b.fps, i));
                    }
                    chain.push("format=yuva420p".into());
                    if let Some(fd) = &fade {
                        chain.push(format!("fade=t=in:st=0:d={fd}:alpha=1"));
                        chain.push(format!(
                            "fade=t=out:st={}:d={fd}:alpha=1",
                            secs(dur.saturating_sub(o.fade_ms))
                        ));
                    }
                    if o.opacity < 1.0 {
                        chain.push(format!("colorchannelmixer=aa={}", num(o.opacity as f64)));
                    }
                    chain.push(format!("setpts=PTS+{}/TB", secs(o.start_ms)));
                    let ol = b.label("o");
                    b.chain(format!("{}{ol}", chain.join(",")));
                    let (x, y) = if o.kind == OverlayKind::Image {
                        (format!("{rx}+({rw}-w)/2"), format!("{ry}+({rh}-h)/2"))
                    } else {
                        (rx.to_string(), ry.to_string())
                    };
                    let l = b.label("v");
                    b.chain(format!(
                        "{base}{ol}overlay=x={}:y={}:eof_action=pass:enable={enable}{l}",
                        fv(&x),
                        fv(&y)
                    ));
                    base = l;
                }
            }
        }

        // --- subtitles -------------------------------------------------------------------------
        if let Some(subs) = &project.subtitles
            && subs.burn_in
        {
            match opts.subtitles_ass {
                Some(ass) => {
                    let l = b.label("v");
                    // Fonts shipped next to the ASS file (brand fonts from the asset library) are found
                    // through `fontsdir`; system fonts keep working.
                    let fonts = match ass.parent() {
                        Some(dir) if !dir.as_os_str().is_empty() => {
                            format!(":fontsdir={}", fpath(dir))
                        }
                        _ => String::new(),
                    };
                    b.chain(format!("{base}subtitles=filename={}{fonts}{l}", fpath(ass)));
                    base = l;
                }
                None => b
                    .notes
                    .push("subtitles.burn_in is set but no ASS file was supplied".into()),
            }
        }

        // --- watermark -------------------------------------------------------------------------
        if let Some(wm) = &project.watermark {
            let path = local(&wm.source)?;
            facts_for(facts, path)?;
            let k = b.input(
                vec![
                    "-loop".into(),
                    "1".into(),
                    "-framerate".into(),
                    num(b.fps),
                    "-t".into(),
                    main_s.clone(),
                ],
                path,
            );
            let ww = even(wm.size * b.w as f64);
            let m = (wm.margin * b.w as f64).round() as i64;
            let (x, y) = match wm.position {
                Corner::TopLeft => (format!("{m}"), format!("{m}")),
                Corner::TopRight => (format!("W-w-{m}"), format!("{m}")),
                Corner::BottomLeft => (format!("{m}"), format!("H-h-{m}")),
                Corner::BottomRight => (format!("W-w-{m}"), format!("H-h-{m}")),
                Corner::Center => ("(W-w)/2".to_string(), "(H-h)/2".to_string()),
            };
            let wl = b.label("w");
            b.chain(format!(
                "[{k}:v]scale={ww}:-2,format=rgba,colorchannelmixer=aa={}{wl}",
                num(wm.opacity as f64)
            ));
            let l = b.label("v");
            b.chain(format!(
                "{base}{wl}overlay=x={}:y={}:eof_action=pass{l}",
                fv(&x),
                fv(&y)
            ));
            base = l;
        }
        v = Some(base);
    }

    // --- audio mix -------------------------------------------------------------------------------
    let mut voice = vec![main_audio];
    let mut ducked = Vec::new();
    let mut plain = Vec::new();
    for (ti, t) in project.audio.iter().enumerate() {
        if t.start_ms >= main_ms {
            continue;
        }
        let path = local(&t.source)?;
        let f = *facts_for(facts, path)?;
        if !f.has_audio {
            b.notes
                .push(format!("audio track {path} has no audio stream, skipped"));
            continue;
        }
        check_in_source(&format!("audio[{ti}]"), t.in_ms, &f)?;
        let len = t.length_ms().min(main_ms - t.start_ms);
        let k = b.input(
            vec!["-ss".into(), secs(t.in_ms), "-t".into(), secs(len)],
            path,
        );
        let mut chain = vec![
            format!("[{k}:a]asetpts=PTS-STARTPTS"),
            "aresample=48000".into(),
            "aformat=sample_fmts=fltp:channel_layouts=stereo".into(),
        ];
        if t.gain_db.abs() > 1e-3 {
            chain.push(format!("volume={}dB", num(t.gain_db as f64)));
        }
        if t.fade_in_ms > 0 {
            chain.push(format!("afade=t=in:st=0:d={}", secs(t.fade_in_ms)));
        }
        if t.fade_out_ms > 0 {
            chain.push(format!(
                "afade=t=out:st={}:d={}",
                secs(len.saturating_sub(t.fade_out_ms)),
                secs(t.fade_out_ms)
            ));
        }
        if t.start_ms > 0 {
            chain.push(format!("adelay=delays={}:all=1", t.start_ms));
        }
        let l = b.label("t");
        b.chain(format!("{}{l}", chain.join(",")));
        match (t.role, t.duck) {
            (AudioRole::Voice, _) => voice.push(l),
            (_, true) => ducked.push(l),
            _ => plain.push(l),
        }
    }
    let mut voice_bus = b.mix(&voice, "first");
    let fx = project.audio_fx;
    let mut fx_chain = Vec::new();
    if fx.dereverb {
        // Approximation: high-pass rumble, then a gentle downward expander that shortens tails.
        fx_chain.push("highpass=f=80".to_string());
        fx_chain.push("agate=threshold=0.015:ratio=1.8:range=0.3:attack=5:release=120".to_string());
    }
    if fx.denoise {
        fx_chain.push("afftdn=nr=12:nf=-40:tn=1".to_string());
    }
    if !fx_chain.is_empty() {
        let l = b.label("a");
        b.chain(format!("{voice_bus}{}{l}", fx_chain.join(",")));
        voice_bus = l;
    }
    let mut final_inputs = Vec::new();
    if ducked.is_empty() {
        final_inputs.push(voice_bus);
    } else {
        let (key, keep) = (b.label("k"), b.label("a"));
        b.chain(format!("{voice_bus}asplit=2{keep}{key}"));
        let music = b.mix(&ducked, "longest");
        let dl = b.label("d");
        b.chain(format!(
            "{music}{key}sidechaincompress=threshold=0.03:ratio=8:attack=15:release=400:knee=4:makeup=1{dl}"
        ));
        final_inputs.push(keep);
        final_inputs.push(dl);
    }
    final_inputs.extend(plain);
    let mut a = b.mix(&final_inputs, "first");

    // --- intro / outro ---------------------------------------------------------------------------
    let mut total_ms = main_ms;
    if project.intro.is_some() || project.outro.is_some() {
        let mut parts = Vec::new();
        let mut before = 0u64;
        if let Some(r) = &project.intro {
            let seg = ref_segment(r, facts, "intro")?;
            let frames = b.frames_between(0, seg.out_ms());
            let (sv, sa) = b.segment(&seg, frames);
            parts.push((sv, sa, seg.out_ms(), 0));
            before = seg.out_ms();
        }
        parts.push((v.clone(), a.clone(), main_ms, 0));
        if let Some(r) = &project.outro {
            let seg = ref_segment(r, facts, "outro")?;
            let start = before + main_ms;
            let frames = b.frames_between(start, start + seg.out_ms());
            let (sv, sa) = b.segment(&seg, frames);
            parts.push((sv, sa, seg.out_ms(), 0));
        }
        let (jv, ja, len) = b.join(parts);
        v = jv;
        a = ja;
        total_ms = len;
    }

    // --- final video -----------------------------------------------------------------------------
    let video_out = if let Some(vl) = v {
        let mut f = Vec::new();
        if (s.out_width, s.out_height) != (s.work_width, s.work_height) {
            f.push(format!(
                "scale={ow}:{oh}:force_original_aspect_ratio=decrease,pad={ow}:{oh}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1",
                ow = s.out_width,
                oh = s.out_height
            ));
        }
        f.push("format=yuv420p".into());
        b.chain(format!("{vl}{}[vout]", f.join(",")));
        Some("[vout]".to_string())
    } else {
        None
    };

    // --- final audio -----------------------------------------------------------------------------
    let master = match opts.loudnorm {
        LoudnormStage::Off => "anull".to_string(),
        LoudnormStage::Measure { target } => {
            format!(
                "loudnorm=I={}:TP=-1.5:LRA=11:print_format=json",
                num(target as f64)
            )
        }
        LoudnormStage::Dynamic { target } => {
            format!(
                "loudnorm=I={}:TP=-1.5:LRA=11,aresample=48000",
                num(target as f64)
            )
        }
        LoudnormStage::Apply { target, measured } => format!(
            "loudnorm=I={}:TP=-1.5:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:offset={}:linear=true:print_format=summary,aresample=48000",
            num(target as f64),
            num(measured.integrated_lufs),
            num(measured.true_peak_dbtp),
            num(measured.lra),
            num(measured.threshold_lufs),
            num(measured.offset)
        ),
    };
    b.chain(format!("{a}{master}[aout]"));

    Ok(Plan {
        inputs: b.inputs,
        filter: b.chains.join(";\n"),
        video_out,
        audio_out: "[aout]".into(),
        duration_ms: total_ms,
        files: b.files,
        notes: b.notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::*;
    use crate::render::presets::Preset;

    fn facts() -> Facts {
        let video = SourceFacts {
            duration_ms: 60_000,
            has_audio: true,
            has_video: true,
            is_image: false,
            width: 1920,
            height: 1080,
        };
        let mut f = Facts::new();
        f.insert("a.mp4".into(), video);
        f.insert(
            "b.mp4".into(),
            SourceFacts {
                has_audio: false,
                ..video
            },
        );
        f.insert(
            "music.mp3".into(),
            SourceFacts {
                has_video: false,
                ..video
            },
        );
        f.insert(
            "voice.wav".into(),
            SourceFacts {
                has_video: false,
                ..video
            },
        );
        f.insert(
            "logo.png".into(),
            SourceFacts {
                duration_ms: 0,
                has_audio: false,
                is_image: true,
                width: 200,
                height: 100,
                ..video
            },
        );
        f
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

    fn plan(p: &Project, preset: Preset, stage: LoudnormStage, audio_only: bool) -> Plan {
        let s = preset.settings(&p.canvas);
        let opts = GraphOptions {
            settings: &s,
            subtitles_ass: Some(Path::new(r"C:\subs\a'b.ass")),
            work_dir: Path::new("/tmp/w"),
            default_font: None,
            loudnorm: stage,
            audio_only,
        };
        build(p, &facts(), &opts).unwrap()
    }

    #[test]
    fn escaping() {
        assert_eq!(fv("if(lt(t,1),2,3)"), r"if(lt(t\,1)\,2\,3)");
        assert_eq!(fpath(Path::new(r"C:\a b\x.ass")), r"C\\:/a b/x.ass");
        assert_eq!(fv("it's"), r"it\\\'s");
        assert_eq!(num(1.0), "1");
        assert_eq!(num(0.04), "0.04");
        assert_eq!(num(-0.00001), "0");
        assert_eq!(secs(1500), "1.5");
        assert_eq!(atempo_chain(1.0), "");
        assert_eq!(atempo_chain(3.0), ",atempo=2,atempo=1.5");
        assert_eq!(atempo_chain(0.25), ",atempo=0.5,atempo=0.5");
    }

    #[test]
    fn keyframes() {
        assert_eq!(keyframe_expr("t", &[]), "0");
        assert_eq!(keyframe_expr("t", &[(1.0, 0.5, Easing::Linear)]), "0.5");
        assert_eq!(
            keyframe_expr(
                "t",
                &[(0.0, 1.0, Easing::Linear), (2.0, 2.0, Easing::Linear)]
            ),
            "if(lt(t,0),1,if(lt(t,2),1+1*(t-0)/2,2))"
        );
        assert_eq!(
            keyframe_expr(
                "it",
                &[
                    (0.0, 1.0, Easing::Smooth),
                    (1.0, 1.0, Easing::Hold),
                    (1.0, 1.5, Easing::Hold)
                ]
            ),
            "if(lt(it,0),1,if(lt(it,1),1,if(lt(it,1),1,1.5)))"
        );
    }

    #[test]
    fn simple_cut_timeline() {
        let mut p = Project::new(1920, 1080, 30.0);
        p.video.push(clip("a.mp4", 1000, 3000));
        p.video.push(clip("b.mp4", 0, 1000));
        p.audio_fx.loudness_lufs = None;
        let plan = plan(&p, Preset::Youtube, LoudnormStage::Off, false);
        assert_eq!(plan.duration_ms, 3000);
        assert_eq!(plan.inputs.len(), 2);
        assert_eq!(plan.inputs[0].pre_args, ["-ss", "1", "-t", "2"]);
        let expected = "\
[0:v]setpts=PTS-STARTPTS,fps=30,scale=1920:1080:force_original_aspect_ratio=increase,crop=1920:1080,format=yuv420p,setsar=1,trim=end_frame=60[v1];
[0:a]asetpts=PTS-STARTPTS,aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,volume=1,apad,atrim=end_sample=96000[a2];
[1:v]setpts=PTS-STARTPTS,fps=30,scale=1920:1080:force_original_aspect_ratio=increase,crop=1920:1080,format=yuv420p,setsar=1,trim=end_frame=30[v3];
anullsrc=r=48000:cl=stereo,atrim=end_sample=48000[a4];
[v1][a2][v3][a4]concat=n=2:v=1:a=1[v5][a6];
[v5]format=yuv420p[vout];
[a6]anull[aout]";
        assert_eq!(plan.filter, expected);
    }

    /// Regression: eight 1818 ms clips (one bar at 132 BPM) at 30 fps were cut to 55 frames each (440 in
    /// total = 14.67 s) while audio, music and subtitles run 14.544 s – the picture drifted 2–3 frames
    /// late by the last cut. Cumulative rounding keeps the total at round(14.544 s × 30) = 436 frames and
    /// every cut within half a frame of its timeline time.
    #[test]
    fn many_short_clips_do_not_drift() {
        let mut p = Project::new(1080, 1920, 30.0);
        for _ in 0..8 {
            p.video.push(clip("a.mp4", 0, 1818));
        }
        p.audio_fx.loudness_lufs = None;
        let plan = plan(&p, Preset::Reels, LoudnormStage::Off, false);
        let frames: Vec<u64> = plan
            .filter
            .split("trim=end_frame=")
            .skip(1)
            .map(|r| {
                r.split(|c: char| !c.is_ascii_digit())
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect();
        assert_eq!(frames.len(), 8);
        assert_eq!(frames.iter().sum::<u64>(), 436);
        // Audio segments match their video exactly (concat would otherwise open gaps that the encoder's
        // `-r` fills with duplicated frames).
        let samples: Vec<u64> = plan
            .filter
            .split("end_sample=")
            .skip(1)
            .map(|r| {
                r.split(|c: char| !c.is_ascii_digit())
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect();
        assert_eq!(samples, frames.iter().map(|f| f * 1600).collect::<Vec<_>>());
        let mut acc = 0u64;
        for (i, f) in frames.iter().enumerate() {
            acc += f;
            let cut_ms = (i as f64 + 1.0) * 1818.0;
            assert!(
                (acc as f64 * 1000.0 / 30.0 - cut_ms).abs() <= 1000.0 / 60.0 + 1e-9,
                "cut {i}"
            );
        }
    }

    #[test]
    fn crossfade_speed_crop_zoom() {
        let mut p = Project::new(1080, 1920, 30.0);
        let mut a = clip("a.mp4", 0, 4000);
        a.crop = vec![
            CropKeyframe {
                at_ms: 0,
                x: 0.1,
                y: 0.0,
                w: 0.31640625,
                h: 1.0,
            },
            CropKeyframe {
                at_ms: 2000,
                x: 0.5,
                y: 0.0,
                w: 0.31640625,
                h: 1.0,
            },
        ];
        a.zoom = vec![
            ZoomKeyframe {
                at_ms: 1000,
                scale: 1.0,
                center_x: 0.5,
                center_y: 0.5,
                easing: Easing::Smooth,
            },
            ZoomKeyframe {
                at_ms: 2000,
                scale: 1.3,
                center_x: 0.5,
                center_y: 0.4,
                easing: Easing::Smooth,
            },
        ];
        let mut b2 = clip("a.mp4", 10_000, 14_000);
        b2.speed = 2.0;
        b2.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration_ms: 500,
        });
        p.video.push(a);
        p.video.push(b2);
        let plan = plan(&p, Preset::Shorts, LoudnormStage::Off, false);
        assert_eq!(plan.duration_ms, 5500);
        let f = &plan.filter;
        assert!(f.contains(r"crop=w=trunc(iw*0.3164/2)*2:h=trunc(ih*1/2)*2:x=clip(iw*(if(lt(t\,0)\,0.1\,if(lt(t\,2)\,0.1+0.4*((t-0)/2)*((t-0)/2)*(3-2*((t-0)/2))\,0.5)))\,0\,iw-ow)"), "{f}");
        assert!(f.contains("scale=2160:3840,zoompan=z="), "{f}");
        assert!(f.contains(":d=1:s=1080x1920:fps=30"), "{f}");
        assert!(f.contains("setpts=PTS/2,fps=30"), "{f}");
        assert!(f.contains(",atempo=2,volume=1"), "{f}");
        assert!(
            f.contains("xfade=transition=fade:duration=0.5:offset=3.5"),
            "{f}"
        );
        assert!(f.contains("acrossfade=d=0.5:c1=tri:c2=tri"), "{f}");
        // Canvas already 1080x1920: no letterboxing step.
        assert!(!f.contains("pad="), "{f}");
    }

    #[test]
    fn overlays_watermark_subtitles_intro() {
        let mut p = Project::new(1920, 1080, 25.0);
        p.video.push(clip("a.mp4", 0, 10_000));
        p.overlays.push(Overlay {
            id: "t".into(),
            kind: OverlayKind::Text,
            source: None,
            start_ms: 1000,
            end_ms: 3000,
            in_ms: 0,
            rect: Rect {
                x: 0.1,
                y: 0.8,
                w: 0.8,
                h: 0.1,
            },
            opacity: 0.9,
            text: Some(TextStyle {
                text: "Hallo, Welt: 100%".into(),
                font_size: 64,
                color: "#FFFFFF".into(),
                font_file: Some(r"C:\Windows\Fonts\arial.ttf".into()),
                box_color: Some("#00000080".into()),
                align: TextAlign::Center,
            }),
            fade_ms: 200,
            ken_burns: false,
        });
        p.overlays.push(Overlay {
            id: "b".into(),
            kind: OverlayKind::Broll,
            source: Some(MediaSource::path("b.mp4")),
            start_ms: 4000,
            end_ms: 6000,
            in_ms: 500,
            rect: Rect::FULL,
            opacity: 1.0,
            text: None,
            fade_ms: 0,
            ken_burns: false,
        });
        p.subtitles = Some(Subtitles {
            cues: vec![],
            style: SubtitleStyle::default(),
            burn_in: true,
            ..Default::default()
        });
        p.watermark = Some(Watermark {
            source: MediaSource::path("logo.png"),
            position: Corner::TopRight,
            opacity: 0.5,
            size: 0.1,
            margin: 0.02,
        });
        p.intro = Some(ClipRef {
            source: MediaSource::path("b.mp4"),
            in_ms: 0,
            out_ms: Some(2000),
        });
        let plan = plan(&p, Preset::Youtube, LoudnormStage::Off, false);
        assert_eq!(plan.duration_ms, 12_000);
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].1, "Hallo, Welt: 100%");
        let f = &plan.filter;
        assert!(f.contains("drawtext=textfile=/tmp/w/text_0.txt:expansion=none:fontsize=64:fontcolor=0xFFFFFF@1"), "{f}");
        assert!(f.contains(r":fontfile=C\\:/Windows/Fonts/arial.ttf"), "{f}");
        assert!(
            f.contains(":box=1:boxcolor=0x000000@0.502:boxborderw=16"),
            "{f}"
        );
        assert!(f.contains(r"enable=between(t\,1\,3)"), "{f}");
        assert!(f.contains("scale=1920:1080:force_original_aspect_ratio=increase,crop=1920:1080,format=yuva420p,setpts=PTS+4/TB"), "{f}");
        assert!(
            f.contains(r"overlay=x=0:y=0:eof_action=pass:enable=between(t\,4\,6)"),
            "{f}"
        );
        // `C:\subs\a'b.ass` only has a parent folder on Windows; elsewhere the backslashes belong to the name.
        let expected = if cfg!(windows) {
            r"subtitles=filename=C\\:/subs/a\\\'b.ass:fontsdir=C\\:/subs["
        } else {
            r"subtitles=filename=C\\:/subs/a\\\'b.ass["
        };
        assert!(f.contains(expected), "{f}");
        assert!(
            f.contains("scale=192:-2,format=rgba,colorchannelmixer=aa=0.5"),
            "{f}"
        );
        assert!(f.contains("overlay=x=W-w-38:y=38:eof_action=pass"), "{f}");
        assert!(f.contains("concat=n=2:v=1:a=1"), "{f}");
        // Overlay inputs: b-roll seeks into the source, watermark loops for the main length.
        assert!(
            plan.inputs
                .iter()
                .any(|i| i.pre_args == ["-ss", "0.5", "-t", "2"])
        );
        assert!(
            plan.inputs
                .iter()
                .any(|i| i.path == "logo.png" && i.pre_args.contains(&"10".to_string()))
        );
    }

    #[test]
    fn broll_image_ken_burns() {
        let mut p = Project::new(1080, 1920, 30.0);
        p.video.push(clip("a.mp4", 0, 10_000));
        let broll = |id: &str, start_ms: u64, ken_burns: bool| Overlay {
            id: id.into(),
            kind: OverlayKind::Broll,
            source: Some(MediaSource::path("logo.png")),
            start_ms,
            end_ms: start_ms + 2000,
            in_ms: 0,
            rect: Rect::FULL,
            opacity: 1.0,
            text: None,
            fade_ms: 0,
            ken_burns,
        };
        p.overlays.push(broll("k", 1000, true));
        p.overlays.push(broll("s", 5000, false));
        let f = plan(&p, Preset::Master, LoudnormStage::Off, false).filter;
        assert!(
            f.contains(r"crop=1080:1920,scale=2160:3840,zoompan=z=1+0.12*min(1\,on/60):x=clip(iw*(0.44+0.12*min(1\,on/60))-iw/zoom/2\,0\,iw-iw/zoom):y=(ih-ih/zoom)/2:d=1:s=1080x1920:fps=30,format=yuva420p"),
            "{f}"
        );
        assert_eq!(f.matches("zoompan").count(), 1, "{f}");
        // Off by default and not written to JSON then.
        let json = serde_json::to_value(&p.overlays[1]).unwrap();
        assert!(json.get("ken_burns").is_none());
    }

    #[test]
    fn ducking_and_fx() {
        let mut p = Project::new(1920, 1080, 30.0);
        p.video.push(clip("a.mp4", 0, 10_000));
        p.audio.push(AudioTrack {
            id: "m".into(),
            source: MediaSource::path("music.mp3"),
            role: AudioRole::Music,
            start_ms: 0,
            in_ms: 0,
            out_ms: 30_000,
            gain_db: -6.0,
            duck: true,
            fade_in_ms: 1000,
            fade_out_ms: 2000,
        });
        p.audio.push(AudioTrack {
            id: "v".into(),
            source: MediaSource::path("voice.wav"),
            role: AudioRole::Voice,
            start_ms: 2000,
            in_ms: 0,
            out_ms: 3000,
            gain_db: 0.0,
            duck: false,
            fade_in_ms: 0,
            fade_out_ms: 0,
        });
        p.audio_fx.denoise = true;
        p.audio_fx.dereverb = true;
        let measured = Loudness {
            integrated_lufs: -20.0,
            true_peak_dbtp: -3.0,
            lra: 5.0,
            threshold_lufs: -30.5,
            offset: 0.3,
        };
        let full = plan(
            &p,
            Preset::Youtube,
            LoudnormStage::Apply {
                target: -14.0,
                measured,
            },
            false,
        );
        let f = &full.filter;
        // Music is cut to the timeline, faded, attenuated.
        assert!(f.contains("[1:a]asetpts=PTS-STARTPTS,aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,volume=-6dB,afade=t=in:st=0:d=1,afade=t=out:st=8:d=2"), "{f}");
        assert!(f.contains("adelay=delays=2000:all=1"), "{f}");
        assert!(
            f.contains("amix=inputs=2:normalize=0:duration=first"),
            "{f}"
        );
        assert!(f.contains("highpass=f=80,agate="), "{f}");
        assert!(f.contains("afftdn=nr=12:nf=-40:tn=1"), "{f}");
        assert!(f.contains("asplit=2"), "{f}");
        assert!(
            f.contains("sidechaincompress=threshold=0.03:ratio=8"),
            "{f}"
        );
        assert!(f.contains("loudnorm=I=-14:TP=-1.5:LRA=11:measured_I=-20:measured_TP=-3:measured_LRA=5:measured_thresh=-30.5:offset=0.3:linear=true"), "{f}");
        assert_eq!(full.inputs[1].pre_args, ["-ss", "0", "-t", "10"]);

        let measure = plan(
            &p,
            Preset::Youtube,
            LoudnormStage::Measure { target: -14.0 },
            true,
        );
        assert!(measure.video_out.is_none());
        assert!(!measure.filter.contains(":v]"), "{}", measure.filter);
        assert!(measure.filter.contains("print_format=json"));
    }

    #[test]
    fn letterbox_for_vertical_preset_and_preview() {
        let mut p = Project::new(1920, 1080, 30.0);
        p.video.push(clip("a.mp4", 0, 1000));
        let plan1 = plan(&p, Preset::Tiktok, LoudnormStage::Off, false);
        assert!(
            plan1
                .filter
                .contains("scale=1080:1920:force_original_aspect_ratio=decrease,pad=1080:1920")
        );
        let prev = plan(
            &p,
            Preset::Preview,
            LoudnormStage::Dynamic { target: -14.0 },
            false,
        );
        assert!(
            prev.filter
                .contains("scale=640:360:force_original_aspect_ratio=increase")
        );
        assert!(
            prev.filter
                .contains("loudnorm=I=-14:TP=-1.5:LRA=11,aresample=48000[aout]")
        );
    }

    fn opts_for(s: &EncodeSettings) -> GraphOptions<'_> {
        GraphOptions {
            settings: s,
            subtitles_ass: None,
            work_dir: Path::new("."),
            default_font: None,
            loudnorm: LoudnormStage::Off,
            audio_only: false,
        }
    }

    #[test]
    fn oversized_crossfade_is_clamped() {
        // Bypasses validation on purpose: the builder itself must not underflow.
        let mut p = Project::new(1920, 1080, 30.0);
        p.video.push(clip("a.mp4", 0, 1000));
        let mut b = clip("a.mp4", 0, 600);
        b.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration_ms: u64::MAX,
        });
        p.video.push(b);
        let s = Preset::Youtube.settings(&p.canvas);
        let plan = build(&p, &facts(), &opts_for(&s)).unwrap();
        // Clamped to half of the shorter neighbour: 300 ms.
        assert!(
            plan.filter
                .contains("xfade=transition=fade:duration=0.3:offset=0.7"),
            "{}",
            plan.filter
        );
        assert_eq!(plan.duration_ms, 1300);
    }

    #[test]
    fn ranges_outside_the_source_fail() {
        let mut p = Project::new(1920, 1080, 30.0);
        let s = Preset::Youtube.settings(&p.canvas);
        p.video.push(clip("a.mp4", 60_000, 61_000));
        match build(&p, &facts(), &opts_for(&s)) {
            Err(MediaError::InvalidProject(e)) => {
                assert_eq!(e[0].path, "video[0]");
                assert!(matches!(
                    e[0].kind,
                    ValidationErrorKind::OutsideSource {
                        in_ms: 60_000,
                        duration_ms: 60_000
                    }
                ));
            }
            other => panic!("{other:?}"),
        }
        let mut p = Project::new(1920, 1080, 30.0);
        p.video.push(clip("a.mp4", 0, 1000));
        p.audio.push(AudioTrack {
            id: String::new(),
            source: MediaSource::path("music.mp3"),
            role: AudioRole::Music,
            start_ms: 0,
            in_ms: 70_000,
            out_ms: 80_000,
            gain_db: 0.0,
            duck: false,
            fade_in_ms: 0,
            fade_out_ms: 0,
        });
        match build(&p, &facts(), &opts_for(&s)) {
            Err(MediaError::InvalidProject(e)) => assert_eq!(e[0].path, "audio[0]"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unresolved_sources_fail() {
        let mut p = Project::new(1920, 1080, 30.0);
        p.video.push(Clip {
            source: MediaSource::Asset { id: "x".into() },
            ..clip("", 0, 1000)
        });
        let s = Preset::Youtube.settings(&p.canvas);
        let opts = GraphOptions {
            settings: &s,
            subtitles_ass: None,
            work_dir: Path::new("."),
            default_font: None,
            loudnorm: LoudnormStage::Off,
            audio_only: false,
        };
        assert!(matches!(
            build(&p, &facts(), &opts),
            Err(MediaError::UnresolvedSource(_))
        ));
    }
}
