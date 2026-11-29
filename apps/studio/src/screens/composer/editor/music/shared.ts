/**
 * Glue between the music engine, the asset library and the editor project: remember which song text made
 * which audio track, put generated music into the library ("Selbst erzeugt (Fanout Synth)"), detect speech
 * (ducking default) and give the beat grid of any music track.
 */
import type { Analysis } from '../../../../lib/engine';
import { hub, type Asset } from '../../../../lib/hub';
import type { AudioTrack, Clip, MediaSource, Project } from '../../../../lib/project';
import { SYNTH_LICENSE, type BeatGrid } from '../../../../lib/synth';
import type { useUploads } from '../../../../lib/uploads';
import { newId } from '../ops';
import { rememberName } from '../resolve';
import { placeGrid, type TimelineGrid } from './beatSync';

// ---------------------------------------------------------------------------------------------------------
// Generated tracks (song text per audio track id, kept on this computer)
// ---------------------------------------------------------------------------------------------------------

export type GeneratedSong = {
  text: string;
  preset: string | null;
  grid: BeatGrid;
  /** Local WAV in the cache. */
  path: string;
  title: string;
};

export type SfxSettings = { key: string; options: unknown };

const KEY = 'fanout.synth.tracks';
const MAX = 200;

type Stored = { songs: Record<string, GeneratedSong & { at: number }>; sfx: Record<string, SfxSettings & { at: number }> };

function read(): Stored {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Stored>;
    return { songs: raw.songs ?? {}, sfx: raw.sfx ?? {} };
  } catch {
    return { songs: {}, sfx: {} };
  }
}

function write(s: Stored) {
  const trim = <T extends { at: number }>(m: Record<string, T>) => Object.fromEntries(Object.entries(m).sort((a, b) => b[1].at - a[1].at).slice(0, MAX));
  try {
    localStorage.setItem(KEY, JSON.stringify({ songs: trim(s.songs), sfx: trim(s.sfx) }));
  } catch {
    // Storage full: generated tracks still work, only the song text is not remembered.
  }
}

/** Also keyed by asset id, so a teammate's project with the same asset finds the song on this computer. */
export function rememberSong(keys: string[], song: GeneratedSong) {
  const s = read();
  for (const k of keys) s.songs[k] = { ...song, at: Date.now() };
  write(s);
}

export function songFor(track: Pick<AudioTrack, 'id' | 'source'>): GeneratedSong | null {
  const s = read();
  const bySource = track.source.kind === 'asset' ? s.songs[`asset:${track.source.id}`] : track.source.kind === 'path' ? s.songs[`path:${track.source.path}`] : undefined;
  return (track.id && s.songs[track.id]) || bySource || null;
}

export function rememberSfx(trackId: string, settings: SfxSettings) {
  const s = read();
  s.sfx[trackId] = { ...settings, at: Date.now() };
  write(s);
}

export function sfxSettingsFor(trackId: string): SfxSettings | null {
  return read().sfx[trackId] ?? null;
}

// ---------------------------------------------------------------------------------------------------------
// Grid of a music track
// ---------------------------------------------------------------------------------------------------------

/** Timeline beat grid of a music track: the synth grid for generated music, else the beat analysis. */
export function gridOfTrack(track: AudioTrack, analysis: Analysis | null): { grid: TimelineGrid; generated: boolean; confidence: number } | null {
  const song = songFor(track);
  if (song) return { grid: placeGrid(song.grid, track), generated: true, confidence: 1 };
  const beats = analysis?.beats;
  if (!beats || beats.beats_ms.length < 4) return null;
  return { grid: placeGrid(beats, track), generated: false, confidence: beats.confidence };
}

// ---------------------------------------------------------------------------------------------------------
// Speech detection (ducking default)
// ---------------------------------------------------------------------------------------------------------

/** True when the clips' sound is mostly not silence (someone talks or there is live sound). */
export function hasSpeech(clips: Clip[], analysisFor: (s: MediaSource) => Analysis | null): boolean {
  let total = 0;
  let loud = 0;
  for (const c of clips) {
    const a = analysisFor(c.source);
    if (!a || !a.info.has_audio) continue;
    const len = Math.max(0, c.out_ms - c.in_ms);
    const silent = a.silences.reduce((s, i) => s + Math.max(0, Math.min(c.out_ms, i.end_ms) - Math.max(c.in_ms, i.start_ms)), 0);
    total += len;
    loud += Math.max(0, len - silent);
  }
  return total > 0 && loud / total > 0.35;
}

// ---------------------------------------------------------------------------------------------------------
// Asset library
// ---------------------------------------------------------------------------------------------------------

type Uploads = ReturnType<typeof useUploads>;

/**
 * Uploads a generated WAV to the asset library as music with the synth licence note. Returns the asset, or
 * null when the upload is not possible (offline, no permission) – the caller then keeps the local file.
 */
export async function saveToLibrary(uploads: Uploads, path: string, name: string, durationMs: number, preset: string | null): Promise<Asset> {
  const filename = `${name.replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'Musik'}.wav`;
  const asset = await uploads.start<Asset>({
    kind: 'asset',
    path,
    query: { filename, duration_ms: String(Math.round(durationMs)) },
    note: 'Erzeugte Musik für die Bibliothek',
  });
  const tags = ['musik', 'selbst erzeugt', ...(preset ? [preset.replace(/_/g, ' ')] : [])];
  const updated = await hub.updateAsset(asset.id, { license_note: SYNTH_LICENSE, tags }).catch(() => asset);
  rememberName({ kind: 'asset', id: asset.id }, filename);
  return updated;
}

/** A full-length music track for the timeline, faded in/out, ducked when `duck`. */
export function musicTrack(source: MediaSource, totalMs: number, durationMs: number, duck: boolean, role: AudioTrack['role'] = 'music'): AudioTrack {
  const len = Math.max(500, Math.min(totalMs, Math.round(durationMs)));
  return {
    id: newId(role === 'sfx' ? 'sfx' : 'aud'),
    source,
    role,
    start_ms: 0,
    in_ms: 0,
    out_ms: len,
    gain_db: role === 'sfx' ? -4 : duck ? -10 : -6,
    duck: role === 'music' ? duck : false,
    fade_in_ms: role === 'sfx' ? 0 : Math.min(500, Math.floor(len / 8)),
    fade_out_ms: role === 'sfx' ? 0 : Math.min(2000, Math.floor(len / 6)),
  };
}

export function replaceTrack(p: Project, id: string | null, track: AudioTrack): Project {
  const audio = p.audio ?? [];
  if (id && audio.some((a) => a.id === id)) return { ...p, audio: audio.map((a) => (a.id === id ? { ...track, id } : a)) };
  return { ...p, audio: [...audio, track] };
}
