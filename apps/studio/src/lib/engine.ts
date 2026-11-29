/**
 * Typed client for the local media engine in the Rust side (`src-tauri/src/{engine,media,transcribe,localai}.rs`):
 * ffmpeg, probing, analysis, thumbnails, rendering, whisper transcription and the local AI server.
 *
 * Long-running calls take a job id; progress arrives as `engine-progress` events and `cancelJob` aborts.
 * Use `startJob` to get both wired up. Errors are `HubError`s with German messages (`detail` holds the
 * technical text for tooltips).
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { HubError, toHubError } from './hub';
import type { Project } from './project';

/** Where a project comes from: `trusted` = made here from files the user picked; `restricted` = from the Hub or an agent. */
export type Trust = 'trusted' | 'restricted';

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    throw toHubError(err);
  }
}

export const isCanceled = (err: unknown) => err instanceof HubError && err.code === 'canceled';

// ---------------------------------------------------------------------------------------------------------
// Jobs
// ---------------------------------------------------------------------------------------------------------

export type JobStage = 'download' | 'extract' | 'analyse' | 'measure' | 'render' | 'decode' | 'load' | 'transcribe' | string;
export type JobProgress = { job_id: string; stage: JobStage; fraction: number; done?: number; total?: number };

export type Job<T> = { id: string; promise: Promise<T>; cancel: () => void };

/** Runs a cancellable engine call and forwards its progress events. */
export function startJob<T>(run: (jobId: string) => Promise<T>, onProgress?: (p: JobProgress) => void): Job<T> {
  const id = crypto.randomUUID();
  const unlisten = onProgress
    ? listen<JobProgress>('engine-progress', ({ payload }) => {
        if (payload.job_id === id) onProgress(payload);
      })
    : Promise.resolve(() => {});
  const promise = unlisten.then(() => run(id)).finally(() => void unlisten.then((fn) => fn()));
  return { id, promise, cancel: () => void cancelJob(id) };
}

export const cancelJob = (jobId: string) => call<boolean>('engine_cancel', { jobId });

export const STAGE_LABEL: Record<string, string> = {
  download: 'Wird heruntergeladen',
  extract: 'Wird entpackt',
  analyse: 'Wird analysiert',
  measure: 'Lautstärke wird gemessen',
  render: 'Video wird erstellt',
  decode: 'Ton wird gelesen',
  load: 'Sprachmodell wird geladen',
  transcribe: 'Sprache wird erkannt',
};

// ---------------------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------------------

export type LocalAiConfig = {
  base_url: string;
  model: string;
  timeout_secs: number;
  connect_timeout_secs: number;
  allow_remote: boolean;
  thinking: boolean;
  temperature: number;
  output_language: string;
};

export type MediaSettings = {
  ffmpeg_path: string | null;
  whisper_model: string;
  whisper_language: string;
  localai: LocalAiConfig;
  media_folders: string[];
  picked_files: string[];
  /** Editor defaults per channel id, see screens/composer/editor/defaults.ts. */
  channel_defaults: Record<string, unknown>;
  /** Named subtitle styles, see screens/composer/editor/panels/subtitles/presets.ts. */
  subtitle_presets: unknown[];
};

export const DEFAULT_LOCAL_AI_URL = 'http://127.0.0.1:11434/v1';

export const settings = {
  get: () => call<MediaSettings>('engine_settings'),
  save: (value: MediaSettings) => call<MediaSettings>('engine_save_settings', { settings: value }),
  /** Remembers a file the user picked for the editor; it may then be used by every project. */
  allowFile: (path: string) => call<void>('engine_allow_file', { path }),
  paths: () => call<{ data_dir: string; models_dir: string; cache_dir: string }>('engine_paths'),
};

// ---------------------------------------------------------------------------------------------------------
// ffmpeg, probe, analysis, frames
// ---------------------------------------------------------------------------------------------------------

export type FfmpegStatus = {
  found: boolean;
  version: string | null;
  origin: 'configured' | 'data_dir' | 'path' | null;
  path: string | null;
  problem: { code: string; message: string; detail?: string } | null;
  downloadable: boolean;
};

export type VideoInfo = {
  codec: string | null;
  width: number;
  height: number;
  display_width: number;
  display_height: number;
  rotation: number;
  fps: number | null;
};

export type MediaInfo = {
  duration_ms: number;
  format_name: string | null;
  size_bytes: number | null;
  video: VideoInfo | null;
  audio: { codec: string | null; sample_rate: number | null; channels: number | null } | null;
  has_audio: boolean;
  is_image: boolean;
};

export type Interval = { start_ms: number; end_ms: number };
export type Loudness = { integrated_lufs: number; true_peak_dbtp: number; lra: number };
export type EnergyEnvelope = { hop_ms: number; rms_db: number[]; normalized: number[] };
export type BeatAnalysis = { bpm: number; confidence: number; beats_ms: number[]; downbeats_ms: number[]; onsets_ms: number[] };
export type SceneChange = { at_ms: number; score: number };
export type Moment = { start_ms: number; end_ms: number; score: number };

export type Analysis = {
  info: MediaInfo;
  silences: Interval[];
  loudness: Loudness | null;
  energy: EnergyEnvelope | null;
  beats: BeatAnalysis | null;
  scenes: SceneChange[];
  moments: Moment[];
};

export const media = {
  ffmpegStatus: () => call<FfmpegStatus>('ffmpeg_status'),
  downloadFfmpeg: (onProgress?: (p: JobProgress) => void) => startJob((jobId) => call<FfmpegStatus>('ffmpeg_download', { jobId }), onProgress),
  probe: (path: string, trust: Trust) => call<MediaInfo>('media_probe', { path, trust }),
  analyze: (path: string, trust: Trust, onProgress?: (p: JobProgress) => void) =>
    startJob((jobId) => call<Analysis>('media_analyze', { jobId, path, trust, options: null }), onProgress),
  /** Thumbnail files (asset-protocol paths) at source times; null where none could be made. */
  frames: (path: string, timesMs: number[], trust: Trust, maxWidth = 160) =>
    call<(string | null)[]>('media_frames', { path, timesMs: timesMs.map((t) => Math.max(0, Math.round(t))), maxWidth, trust }),
};

// ---------------------------------------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------------------------------------

export type Preset = 'youtube' | 'shorts' | 'reels' | 'tiktok' | 'master' | 'preview';

export const PRESET_LABEL: Record<Preset, string> = {
  youtube: 'YouTube',
  shorts: 'YouTube Shorts',
  reels: 'Instagram Reels',
  tiktok: 'TikTok',
  master: 'Bestes Original',
  preview: 'Vorschau',
};

export type RenderResult = {
  output: string;
  preset: Preset;
  duration_ms: number;
  width: number;
  height: number;
  warnings: string[];
  hash: string;
  cached: boolean;
};

export const render = {
  /** Exact platform render (cached by project hash unless `output` is given). Sources must be local paths. */
  run: (project: Project, preset: Preset, trust: Trust, opts: { subtitlesAss?: string | null; output?: string | null } = {}, onProgress?: (p: JobProgress) => void) =>
    startJob(
      (jobId) => call<RenderResult>('media_render', { jobId, project, preset, trust, subtitlesAss: opts.subtitlesAss ?? null, output: opts.output ?? null }),
      onProgress,
    ),
  preview: (project: Project, trust: Trust, subtitlesAss: string | null = null, onProgress?: (p: JobProgress) => void) =>
    startJob((jobId) => call<RenderResult>('media_render_preview', { jobId, project, trust, subtitlesAss }), onProgress),
};

// ---------------------------------------------------------------------------------------------------------
// Transcription
// ---------------------------------------------------------------------------------------------------------

export type WhisperModelStatus = {
  model: string;
  id: string;
  label: string;
  hint: string;
  file_name: string;
  size_bytes: number;
  downloaded: boolean;
  path: string;
};

export type TranscriptWord = { start_ms: number; end_ms: number; text: string; prob: number };
export type TranscriptSegment = { start_ms: number; end_ms: number; text: string; words: TranscriptWord[] };
export type Transcript = { language: string; segments: TranscriptSegment[] };

/** Style of `crates/transcribe` (ASS export). Colours `#RRGGBB` / `#RRGGBBAA`. */
export type TranscriptStyle = {
  font_family?: string;
  font_size?: number;
  bold?: boolean;
  primary_color?: string;
  highlight_color?: string;
  outline_color?: string;
  back_color?: string;
  outline_width?: number;
  shadow?: number;
  position?: 'bottom' | 'center' | 'top';
  margin?: number;
  margin_h?: number;
  max_chars_per_line?: number;
  max_lines?: number;
  uppercase?: boolean;
  karaoke?: 'none' | 'karaoke' | 'word_highlight' | 'word_pop';
  /** Opaque box in `back_color` behind each line; `outline_width` is the padding. */
  background_box?: boolean;
};

export type SubtitleFormat = 'srt' | 'vtt' | 'ass';
export type ExportOptions = {
  style?: TranscriptStyle;
  width?: number;
  height?: number;
  /** Font file for ASS; the engine reads its family name and ships it with the ASS file. */
  font_file?: string | null;
};

/** Options of `suggest_cuts` (crates/transcribe); missing fields use the engine defaults. */
export type CutOptions = {
  fillers?: boolean;
  soft_fillers?: boolean;
  pauses?: boolean;
  pause_threshold_ms?: number;
  pause_keep_ms?: number;
  soft_gap_ms?: number;
};

export type CutSuggestion = {
  start_ms: number;
  end_ms: number;
  kind: { kind: 'filler'; word: string; confidence: 'high' | 'low' } | { kind: 'pause'; gap_ms: number };
};

const DEFAULT_CUT_OPTIONS: Required<CutOptions> = { fillers: true, soft_fillers: true, pauses: true, pause_threshold_ms: 700, pause_keep_ms: 150, soft_gap_ms: 250 };

export const transcribe = {
  models: () => call<WhisperModelStatus[]>('whisper_models'),
  downloadModel: (modelId: string, onProgress?: (p: JobProgress) => void) =>
    startJob((jobId) => call<WhisperModelStatus[]>('whisper_download', { jobId, modelId }), onProgress),
  deleteModel: (modelId: string) => call<WhisperModelStatus[]>('whisper_delete', { modelId }),
  /** Model/language default to the settings. */
  file: (path: string, trust: Trust, request: { model?: string; language?: string; initial_prompt?: string } = {}, onProgress?: (p: JobProgress) => void) =>
    startJob((jobId) => call<Transcript>('transcribe_media', { jobId, path, trust, request }), onProgress),
  export: (transcript: Transcript, format: SubtitleFormat, options: ExportOptions = {}) => call<string>('transcript_export', { transcript, format, options }),
  /** Writes the subtitles into the cache and returns the path (burn-in, caption upload). */
  exportFile: (transcript: Transcript, format: SubtitleFormat, options: ExportOptions = {}, trust: Trust = 'trusted') =>
    call<string>('transcript_export_file', { transcript, format, options, trust }),
  cutSuggestions: (transcript: Transcript, options: CutOptions | null = null) =>
    call<CutSuggestion[]>('transcript_cut_suggestions', { transcript, options: options ? { ...DEFAULT_CUT_OPTIONS, ...options } : null }),
  /** Family name of a font file (.ttf/.otf). */
  fontFamily: (path: string, trust: Trust) => call<string>('font_family_name', { path, trust }),
  /** Saves text to a path the user picked in a save dialog. */
  writeTextFile: (path: string, contents: string) => call<void>('write_text_file', { path, contents }),
};

// ---------------------------------------------------------------------------------------------------------
// Local AI
// ---------------------------------------------------------------------------------------------------------

export type AiPlatform = 'youtube' | 'tiktok' | 'instagram';
export type Health = { base_url: string; models: string[]; model_available: boolean };
export type CaptionRequest = { content: string; topic?: string | null; brand_voice?: string | null; hashtags?: number | null };
export type PlatformCaption = { platform: AiPlatform; title: string | null; text: string; hashtags: string[] };
export type TimedText = { start_ms: number; end_ms: number; text: string };
export type Chapter = { start_ms: number; title: string };
export type Sentiment = 'positive' | 'neutral' | 'negative' | 'question' | 'spam';
export type HighlightSegment = TimedText & { energy: number };
export type Highlight = { start_ms: number; end_ms: number; score: number; hook: string; reason: string };
export type SegmentKeywords = { index: number; start_ms: number; end_ms: number; keywords: string[] };

export const localAi = {
  /** Without `config` the saved settings are used; pass one to test an address before saving. */
  health: (config?: LocalAiConfig) => call<Health>('localai_health', { config: config ?? null }),
  models: (config?: LocalAiConfig) => call<string[]>('localai_models', { config: config ?? null }),
  caption: (platform: AiPlatform, request: CaptionRequest) => call<PlatformCaption>('localai_caption', { platform, request }),
  titleVariants: (platform: AiPlatform, content: string, count = 5, brandVoice?: string) =>
    call<string[]>('localai_title_variants', { platform, content, count, brandVoice: brandVoice ?? null }),
  chapters: (segments: TimedText[]) => call<Chapter[]>('localai_chapters', { segments }),
  classifyComments: (comments: { id: string; text: string }[]) => call<{ id: string; sentiment: Sentiment }[]>('localai_classify_comments', { comments }),
  highlights: (segments: HighlightSegment[], options?: { count?: number; min_ms?: number; max_ms?: number }) =>
    call<Highlight[]>('localai_highlights', { segments, options: options ?? null }),
  brollKeywords: (segments: TimedText[]) => call<SegmentKeywords[]>('localai_broll_keywords', { segments }),
};

/** German hint shown wherever a local AI feature is used but nothing answers. */
export const LOCAL_AI_MISSING = 'Lokale KI nicht gefunden – Ollama starten oder in den Einstellungen eine Adresse angeben.';
