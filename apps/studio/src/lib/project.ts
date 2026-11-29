/**
 * Project (edit decision list) – hand-written mirror of `crates/media/src/project.rs`.
 *
 * The JSON uses snake_case field names and snake_case enum tags on both sides; keep this file in
 * sync with the Rust types. Times are integer milliseconds; positions/sizes inside the frame are
 * normalised to 0..1. Overlay, audio-track, subtitle and marker times are relative to the start of
 * the main timeline (the first clip); intro/outro are joined around it by the renderer.
 */

export const PROJECT_VERSION = 1;
export const MIN_SPEED = 0.25;
export const MAX_SPEED = 4;
export const MAX_ZOOM = 5;

export type Canvas = { width: number; height: number; fps: number };

/** Only `path` can be rendered; asset/media ids are resolved to local files before rendering. */
export type MediaSource =
  | { kind: 'path'; path: string }
  | { kind: 'asset'; id: string }
  | { kind: 'media'; id: string };

export type Easing = 'linear' | 'smooth' | 'hold';

/** Crop window in normalised source coordinates; `at_ms` is source time. Size must stay constant. */
export type CropKeyframe = { at_ms: number; x: number; y: number; w: number; h: number };

/** `at_ms` is source time; `scale` 1 = no zoom. */
export type ZoomKeyframe = {
  at_ms: number;
  scale: number;
  center_x?: number; // default 0.5
  center_y?: number; // default 0.5
  easing?: Easing; // default 'smooth'
};

export type TransitionKind = 'cut' | 'crossfade';
export type Transition = { kind: TransitionKind; duration_ms?: number };

export type Clip = {
  id?: string;
  source: MediaSource;
  in_ms: number;
  out_ms: number;
  speed?: number; // default 1
  crop?: CropKeyframe[];
  zoom?: ZoomKeyframe[];
  volume?: number; // linear, default 1
  transition_in?: Transition | null;
};

export type ClipRef = { source: MediaSource; in_ms?: number; out_ms?: number | null };

export type Rect = { x: number; y: number; w: number; h: number };

export type OverlayKind = 'image' | 'video' | 'text' | 'broll';
export type TextAlign = 'left' | 'center' | 'right';

export type TextStyle = {
  text: string;
  font_size?: number; // px at canvas size, default 64
  color?: string; // #RRGGBB[AA], default #FFFFFF
  font_file?: string | null;
  box_color?: string | null;
  align?: TextAlign; // default 'center'
};

export type Overlay = {
  id?: string;
  kind: OverlayKind;
  source?: MediaSource | null; // required unless kind === 'text'
  start_ms: number;
  end_ms: number;
  in_ms?: number;
  rect?: Rect; // default full frame (B-roll full frame = cutaway)
  opacity?: number; // default 1
  text?: TextStyle | null;
  fade_ms?: number;
  /** Slow zoom and pan across a still image (broll/video overlays with an image source). */
  ken_burns?: boolean;
};

export type AudioRole = 'music' | 'voice' | 'sfx';

export type AudioTrack = {
  id?: string;
  source: MediaSource;
  role?: AudioRole; // default 'music'
  start_ms: number;
  in_ms?: number;
  out_ms: number;
  gain_db?: number;
  duck?: boolean;
  fade_in_ms?: number;
  fade_out_ms?: number;
};

export type Word = { start_ms: number; end_ms: number; text: string };
/** Word animation of burned-in subtitles. */
export type KaraokeMode = 'none' | 'karaoke' | 'word_highlight' | 'word_pop';
export type Cue = { start_ms: number; end_ms: number; text: string; words?: Word[] };
export type SubtitlePosition = 'top' | 'center' | 'bottom';

export type SubtitleStyle = {
  font?: string;
  font_size?: number;
  primary_color?: string;
  highlight_color?: string;
  outline_color?: string;
  outline_width?: number;
  bold?: boolean;
  uppercase?: boolean;
  karaoke?: boolean;
  position?: SubtitlePosition;
  margin_v?: number;
  max_words_per_line?: number;
  max_chars_per_line?: number; // default 24
  max_lines?: number; // default 2
  shadow?: number;
  back_color?: string | null;
  background_box?: boolean;
  /** Overrides `karaoke` when set. */
  karaoke_mode?: KaraokeMode | null;
  /** Font file (asset library or a picked file); `font` is then its family name. */
  font_source?: MediaSource | null;
};

export type Subtitles = {
  cues?: Cue[];
  style?: SubtitleStyle;
  burn_in?: boolean;
  /** Per encoding preset (`youtube`, `tiktok` …): burn in or not; missing presets follow `burn_in`. */
  burn_in_presets?: Record<string, boolean>;
  /** Spoken language (ISO 639-1). */
  language?: string | null;
  /** Attach the cues as a caption track to YouTube uploads (default on). */
  youtube_captions?: boolean | null;
};

export type Corner = 'top_left' | 'top_right' | 'bottom_left' | 'bottom_right' | 'center';

export type Watermark = {
  source: MediaSource;
  position?: Corner; // default 'bottom_right'
  opacity?: number; // default 0.8
  size?: number; // fraction of canvas width, default 0.15
  margin?: number; // fraction of canvas width, default 0.03
};

export type AudioFx = {
  /** Target LUFS; `null` disables normalisation. Missing = -14. */
  loudness_lufs?: number | null;
  denoise?: boolean;
  dereverb?: boolean;
};

export type MarkerKind = 'beat' | 'cut_suggestion' | 'filler' | 'silence' | 'highlight';
/** Review state of a suggested marker (default 'pending'). */
export type MarkerStatus = 'pending' | 'accepted' | 'rejected';
export type Marker = {
  /** Stable id for accept/reject; may be missing in projects written by older tools. */
  id?: string;
  /** Timeline time. */
  at_ms: number;
  kind: MarkerKind;
  duration_ms?: number | null;
  label?: string | null;
  score?: number | null;
  status?: MarkerStatus;
  /** Who suggested it, free text (`analysis`, `transcript`, `ai`, `user` …). */
  origin?: string | null;
};

export type Project = {
  version: number;
  canvas: Canvas;
  /** Derived by the engine; do not trust when reading. */
  duration_ms?: number;
  video?: Clip[];
  overlays?: Overlay[];
  audio?: AudioTrack[];
  subtitles?: Subtitles | null;
  intro?: ClipRef | null;
  outro?: ClipRef | null;
  watermark?: Watermark | null;
  audio_fx?: AudioFx;
  markers?: Marker[];
};

/** Validation problem as serialised by the engine (`{ path, code, ...details }`). */
export type ValidationError = { path: string } & (
  | { code: 'unsupported_version'; found: number; supported: number }
  | { code: 'invalid_canvas' }
  | { code: 'invalid_fps' }
  | { code: 'empty_timeline' }
  | { code: 'invalid_range'; start_ms: number; end_ms: number }
  | { code: 'invalid_speed'; speed: number }
  | { code: 'keyframes_not_sorted' }
  | { code: 'keyframe_outside_clip'; at_ms: number }
  | { code: 'invalid_crop' }
  | { code: 'crop_size_changes' }
  | { code: 'invalid_zoom'; scale: number }
  | { code: 'invalid_rect' }
  | { code: 'invalid_opacity' }
  | { code: 'invalid_volume' }
  | { code: 'missing_source' }
  | { code: 'missing_text' }
  | { code: 'invalid_color'; value: string }
  | { code: 'transition_too_long'; duration_ms: number; max_ms: number }
  | { code: 'fades_too_long' }
  | { code: 'invalid_loudness'; lufs: number }
  | { code: 'invalid_watermark_size' }
  | { code: 'outside_timeline'; end_ms: number; timeline_ms: number }
  | { code: 'unsafe_path'; reason: string }
  | { code: 'outside_source'; in_ms: number; duration_ms: number }
);

export type ValidationCode = ValidationError['code'];

/** Empty project for a canvas (same defaults as `Project::new`). */
export function newProject(width: number, height: number, fps: number): Project {
  return {
    version: PROJECT_VERSION,
    canvas: { width, height, fps },
    duration_ms: 0,
    video: [],
    overlays: [],
    audio: [],
    subtitles: null,
    intro: null,
    outro: null,
    watermark: null,
    audio_fx: { loudness_lufs: -14, denoise: false, dereverb: false },
    markers: [],
  };
}

/** Length of a clip on the output timeline (after speed). */
export function clipTimelineMs(clip: Clip): number {
  const speed = clip.speed ?? 1;
  if (clip.out_ms <= clip.in_ms || speed <= 0) return 0;
  return Math.round((clip.out_ms - clip.in_ms) / speed);
}

/** Main timeline length with crossfades, excluding intro/outro (mirrors `Project::timeline_ms`). */
export function timelineMs(project: Project): number {
  let total = 0;
  (project.video ?? []).forEach((clip, i) => {
    const len = clipTimelineMs(clip);
    const t = clip.transition_in;
    const overlap = i > 0 && t?.kind === 'crossfade' ? (t.duration_ms ?? 0) : 0;
    total = Math.max(0, total + len - Math.min(overlap, len));
  });
  return total;
}
