/**
 * New projects and per-channel editor defaults (intro, outro, watermark, loudness). The defaults are a Studio
 * setting keyed by channel id (`channel_defaults` in the engine settings) and are applied automatically when
 * a project is created for a post with that channel.
 */
import type { MediaSettings } from '../../../lib/engine';
import type { Media, Platform } from '../../../lib/hub';
import { newProject, type ClipRef, type MediaSource, type Project, type Watermark } from '../../../lib/project';
import { newId } from './ops';

export type ChannelDefaults = {
  intro?: ClipRef | null;
  outro?: ClipRef | null;
  watermark?: Watermark | null;
  /** Target loudness; undefined = platform default. */
  loudness_lufs?: number | null;
};

export function channelDefaults(settings: MediaSettings | undefined, channelId: string): ChannelDefaults | null {
  const raw = settings?.channel_defaults?.[channelId];
  return raw && typeof raw === 'object' ? (raw as ChannelDefaults) : null;
}

/** First channel (in the given order) that has defaults. */
export function defaultsFor(settings: MediaSettings | undefined, channelIds: string[]): { channelId: string; defaults: ChannelDefaults } | null {
  for (const id of channelIds) {
    const d = channelDefaults(settings, id);
    if (d && (d.intro || d.outro || d.watermark || d.loudness_lufs !== undefined)) return { channelId: id, defaults: d };
  }
  return null;
}

/**
 * Defaults are applied to new, trusted projects automatically, so they may only point at sources that are
 * safe everywhere: asset/media ids (downloaded into the cache) or files the user picked on this computer.
 * A local path from a (possibly shared) project is never accepted.
 */
export function isSafeDefaultSource(source: MediaSource, pickedFiles: string[]): boolean {
  if (source.kind !== 'path') return true;
  // Exact match: the path must be the one the file dialog returned (the engine enforces the same rule).
  return pickedFiles.includes(source.path);
}

/** Drops intro/outro/watermark entries whose source is not safe (see `isSafeDefaultSource`). */
export function sanitizeDefaults(d: ChannelDefaults, pickedFiles: string[]): { defaults: ChannelDefaults; dropped: number } {
  let dropped = 0;
  const keep = <T extends { source: MediaSource }>(v: T | null | undefined): T | null => {
    if (!v) return null;
    if (isSafeDefaultSource(v.source, pickedFiles)) return v;
    dropped++;
    return null;
  };
  return { defaults: { ...d, intro: keep(d.intro), outro: keep(d.outro), watermark: keep(d.watermark) }, dropped };
}

export function applyDefaults(p: Project, d: ChannelDefaults): Project {
  const next = structuredClone(p);
  if (d.intro) next.intro = structuredClone(d.intro);
  if (d.outro) next.outro = structuredClone(d.outro);
  if (d.watermark) next.watermark = structuredClone(d.watermark);
  if (d.loudness_lufs !== undefined) next.audio_fx = { ...next.audio_fx, loudness_lufs: d.loudness_lufs };
  return next;
}

/** Recommended loudness per platform (all three normalise to about −14 LUFS). */
export const PLATFORM_LUFS: Record<Platform, number> = { youtube: -14, tiktok: -14, instagram: -14 };

export const LOUDNESS_OPTIONS: { value: string; label: string }[] = [
  { value: '-14', label: 'Plattform-Standard (−14 LUFS)' },
  { value: '-16', label: 'Etwas leiser (−16 LUFS)' },
  { value: '-11', label: 'Lauter (−11 LUFS)' },
  { value: 'off', label: 'Nicht angleichen' },
];

/** Project for a post's video: one clip with the whole file, canvas from the video. */
export function projectFromMedia(media: Media, fps = 30): Project {
  const width = media.width && media.width > 0 ? media.width : 1080;
  const height = media.height && media.height > 0 ? media.height : 1920;
  // Encoders need even sizes.
  const p = newProject(width - (width % 2), height - (height % 2), Math.round(fps * 100) / 100 || 30);
  p.video = [{ id: newId('clip'), source: { kind: 'media', id: media.id }, in_ms: 0, out_ms: Math.max(1, media.duration_ms ?? 0) }];
  return p;
}
