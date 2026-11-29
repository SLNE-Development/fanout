/**
 * Platform encoding at publish time: which encoding preset each target needs, and a small cache that maps a
 * render (by its hash) to the media already uploaded for it, so publishing the same edit twice uploads nothing.
 */
import { YOUTUBE_SHORT_MAX_MS } from '../../../lib/constants';
import type { Preset } from '../../../lib/engine';
import type { Platform, Post } from '../../../lib/hub';
import type { Canvas } from '../../../lib/project';

export function presetFor(platform: Platform, canvas: Canvas, durationMs: number): Preset {
  const vertical = canvas.height > canvas.width;
  switch (platform) {
    case 'youtube':
      return vertical && durationMs <= YOUTUBE_SHORT_MAX_MS ? 'shorts' : 'youtube';
    case 'tiktok':
      return 'tiktok';
    case 'instagram':
      return 'reels';
  }
}

export type RenderGroup = { preset: Preset; channelIds: string[] };

/** One file is used for all targets when the Hub cannot store a file per target: this preset wins. */
const SINGLE_FILE_ORDER: Preset[] = ['youtube', 'shorts', 'tiktok', 'reels'];

/**
 * One render per distinct preset. Without per-target media in the Hub every target gets the same file, so
 * only one render (the most demanding preset among the targets) is made.
 */
export function planRenders(targets: { channelId: string; platform: Platform }[], canvas: Canvas, durationMs: number, perTarget: boolean): RenderGroup[] {
  const groups = new Map<Preset, string[]>();
  for (const t of targets) {
    const preset = presetFor(t.platform, canvas, durationMs);
    groups.set(preset, [...(groups.get(preset) ?? []), t.channelId]);
  }
  if (groups.size === 0) return [];
  if (perTarget || groups.size === 1) return [...groups.entries()].map(([preset, channelIds]) => ({ preset, channelIds }));
  const preset = SINGLE_FILE_ORDER.find((p) => groups.has(p)) ?? [...groups.keys()][0]!;
  return [{ preset, channelIds: targets.map((t) => t.channelId) }];
}

/**
 * Whether this Hub keeps a file per target: it returns `media_id` on every target. `null` = cannot tell yet,
 * because the saved post has no targets (save the draft first).
 */
export function hubHasPerTargetMedia(post: Post): boolean | null {
  if (post.targets.length === 0) return null;
  return post.targets.every((t) => Object.prototype.hasOwnProperty.call(t, 'media_id'));
}

const UPLOADS_KEY = 'fanout.renderUploads';

type UploadMap = Record<string, { media_id: string; at: number }>;

function readUploads(): UploadMap {
  try {
    return JSON.parse(localStorage.getItem(UPLOADS_KEY) ?? '{}') as UploadMap;
  } catch {
    return {};
  }
}

export function uploadedRender(hash: string): string | null {
  return readUploads()[hash]?.media_id ?? null;
}

export function rememberUploadedRender(hash: string, mediaId: string) {
  const map = readUploads();
  map[hash] = { media_id: mediaId, at: Date.now() };
  const entries = Object.entries(map)
    .sort((a, b) => b[1].at - a[1].at)
    .slice(0, 200);
  try {
    localStorage.setItem(UPLOADS_KEY, JSON.stringify(Object.fromEntries(entries)));
  } catch {
    // ignore
  }
}
