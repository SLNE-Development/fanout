/**
 * Typed client for the music engine (`src-tauri/src/synth.rs`, `crates/synth`): style presets, song text
 * checks with German problems (line/column), music and sound-effect renders into the cache, beat grids.
 */
import { invoke } from '@tauri-apps/api/core';
import { startJob, type JobProgress } from './engine';
import { toHubError } from './hub';

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    throw toHubError(err);
  }
}

export type Scale =
  | 'major'
  | 'minor'
  | 'harmonic_minor'
  | 'melodic_minor'
  | 'dorian'
  | 'phrygian'
  | 'lydian'
  | 'mixolydian'
  | 'locrian'
  | 'pentatonic_major'
  | 'pentatonic_minor'
  | 'blues'
  | 'chromatic';

export type PresetInfo = { id: string; name: string; description: string; bpm: number; key: string; scale: Scale; tags: string[] };

export type PresetParams = {
  bpm?: number | null;
  key?: string | null;
  scale?: Scale | null;
  seconds?: number | null;
  intensity?: number | null;
  variation?: number | null;
};

export type SectionMark = { name: string; kind: string; start_bar: number; bars: number; start_ms: number; end_ms: number };
export type BeatGrid = { bpm: number; beat_ms: number; bar_ms: number; beats_ms: number[]; bars_ms: number[]; sections: SectionMark[]; duration_ms: number };

export type SongView = { text: string; title: string; bpm: number; key: string; scale: Scale; seed: number; duration_ms: number; grid: BeatGrid };
export type SongProblem = { line: number | null; column: number | null; message: string; detail: string };
export type SongCheck = { ok: boolean; problems: SongProblem[]; song: SongView | null };

export type MusicRender = { path: string; duration_ms: number; grid: BeatGrid; lufs: number | null; peak_db: number | null; hash: string; cached: boolean };

export type SfxKind = 'riser' | 'downlifter' | 'impact' | 'whoosh' | 'sub_drop' | 'reverse_cymbal';
export type SfxMarker = { at_ms: number; kind: SfxKind; length_ms?: number | null; gain_db: number };
export type SfxRender = { path: string; duration_ms: number; hash: string };

export const synth = {
  presets: () => call<PresetInfo[]>('synth_presets'),
  instantiate: (preset: string, params: PresetParams) => call<SongView>('synth_instantiate', { preset, params }),
  check: (text: string) => call<SongCheck>('synth_check', { text }),
  convert: (text: string, to: 'json' | 'text') => call<string>('synth_convert', { text, to }),
  render: (text: string, seconds: number | null = null, onProgress?: (p: JobProgress) => void) =>
    startJob((jobId) => call<MusicRender>('synth_render', { jobId, text, seconds }), onProgress),
  beatGrid: (text: string) => call<BeatGrid>('synth_beat_grid', { text }),
  sfx: (markers: SfxMarker[], durationMs: number, seed = 1) => call<SfxRender>('synth_sfx', { markers, durationMs, seed }),
  docs: () => call<string>('synth_docs'),
  /** Sharpness (higher = crisper; < 50 blurry) of a video at source times. */
  sharpness: (path: string, timesMs: number[], trust: 'trusted' | 'restricted') =>
    call<(number | null)[]>('clip_sharpness', { path, timesMs: timesMs.map((t) => Math.max(0, Math.round(t))), trust }),
};

/** German names and hints for the style presets (the engine's names are English). */
export const PRESET_LABEL: Record<string, { name: string; hint: string }> = {
  techno_driving: { name: 'Techno – treibend', hint: 'Kräftig, pumpend, für Action und Sport' },
  techno_dark: { name: 'Techno – dunkel', hint: 'Düster und rau, für Nacht und Spannung' },
  techno_minimal: { name: 'Techno – minimal', hint: 'Reduziert, läuft unauffällig mit' },
  house: { name: 'House', hint: 'Warm und tanzbar, für Lifestyle und Events' },
  lofi_chill: { name: 'Lo-Fi – entspannt', hint: 'Ruhig, ideal für Tutorials und Gespräche' },
  ambient_cinematic: { name: 'Filmisch – ruhig', hint: 'Flächen und Glocken, für Landschaften und Stimmung' },
  dnb: { name: 'Drum & Bass', hint: 'Schnell und energiegeladen' },
  trap: { name: 'Trap', hint: 'Halbes Tempo, tiefer Bass, für Hooks und Reaktionen' },
  pop_corporate: { name: 'Pop – freundlich', hint: 'Hell und positiv, für Produkte und Erklärvideos' },
  synthwave: { name: 'Synthwave', hint: '80er-Sound, für Retro und Gaming' },
};

export const presetName = (p: PresetInfo) => PRESET_LABEL[p.id]?.name ?? p.name;

export const KEYS = ['C', 'C#', 'D', 'Eb', 'E', 'F', 'F#', 'G', 'Ab', 'A', 'Bb', 'B'];

export const SCALE_LABEL: Partial<Record<Scale, string>> = {
  major: 'Dur',
  minor: 'Moll',
  harmonic_minor: 'Harmonisch Moll',
  dorian: 'Dorisch',
  phrygian: 'Phrygisch',
  mixolydian: 'Mixolydisch',
  pentatonic_minor: 'Pentatonik Moll',
  pentatonic_major: 'Pentatonik Dur',
  blues: 'Blues',
};

export const SFX_LABEL: Record<SfxKind, string> = {
  riser: 'Anstieg',
  downlifter: 'Abfall',
  impact: 'Einschlag',
  whoosh: 'Wusch',
  sub_drop: 'Tiefer Fall',
  reverse_cymbal: 'Becken rückwärts',
};

/** Licence note of generated music in the asset library. */
export const SYNTH_LICENSE = 'Selbst erzeugt (Fanout Synth)';
