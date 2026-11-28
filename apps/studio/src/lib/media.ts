/**
 * Local media helpers: reading video metadata through a hidden <video>, capturing cover frames, a small
 * thumbnail cache and the mapping from uploaded media to the local file it came from.
 */
import { convertFileSrc } from '@tauri-apps/api/core';
import { files, hub, type Media } from './hub';

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

export function fileExt(path: string): string {
  const name = fileName(path);
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
}

export function baseName(path: string): string {
  const name = fileName(path);
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(0, dot) : name;
}

/**
 * Allows a file the user picked on this computer (or the local original of their own upload) in the asset
 * protocol scope and returns a URL the webview can load. Never use it for paths taken from a project.
 */
export async function localSrc(path: string): Promise<string> {
  await files.registerLocal(path, 'trusted');
  return convertFileSrc(path);
}

export type VideoMeta = { duration_ms: number; width: number; height: number };

function withTimeout<T>(promise: Promise<T>, ms: number, fallback: T): Promise<T> {
  return Promise.race([promise, new Promise<T>((resolve) => setTimeout(() => resolve(fallback), ms))]);
}

/** Reads duration and size of a video; null if the webview cannot decode it. */
export function probeVideo(src: string): Promise<VideoMeta | null> {
  const probe = new Promise<VideoMeta | null>((resolve) => {
    const video = document.createElement('video');
    video.preload = 'metadata';
    video.muted = true;
    video.crossOrigin = 'anonymous';
    const done = (value: VideoMeta | null) => {
      video.removeAttribute('src');
      video.load();
      resolve(value);
    };
    video.onloadedmetadata = () => {
      const duration = Number.isFinite(video.duration) ? Math.round(video.duration * 1000) : 0;
      done({ duration_ms: duration, width: video.videoWidth, height: video.videoHeight });
    };
    video.onerror = () => done(null);
    video.src = src;
  });
  return withTimeout(probe, 15000, null);
}

export function probeAudio(src: string): Promise<{ duration_ms: number } | null> {
  const probe = new Promise<{ duration_ms: number } | null>((resolve) => {
    const audio = document.createElement('audio');
    audio.preload = 'metadata';
    audio.onloadedmetadata = () => resolve(Number.isFinite(audio.duration) ? { duration_ms: Math.round(audio.duration * 1000) } : null);
    audio.onerror = () => resolve(null);
    audio.src = src;
  });
  return withTimeout(probe, 10000, null);
}

export function probeImage(src: string): Promise<{ width: number; height: number } | null> {
  const probe = new Promise<{ width: number; height: number } | null>((resolve) => {
    const img = new Image();
    img.onload = () => resolve({ width: img.naturalWidth, height: img.naturalHeight });
    img.onerror = () => resolve(null);
    img.src = src;
  });
  return withTimeout(probe, 10000, null);
}

function seek(video: HTMLVideoElement, seconds: number): Promise<boolean> {
  return withTimeout(
    new Promise<boolean>((resolve) => {
      const onSeeked = () => {
        video.removeEventListener('seeked', onSeeked);
        resolve(true);
      };
      video.addEventListener('seeked', onSeeked);
      video.currentTime = seconds;
    }),
    8000,
    false,
  );
}

/**
 * Draws frames at the given times into JPEG data URLs (width in px, height follows the aspect ratio).
 * Entries are null when a frame could not be captured.
 */
export async function captureFrames(src: string, timesMs: number[], width = 160): Promise<(string | null)[]> {
  const video = document.createElement('video');
  video.preload = 'auto';
  video.muted = true;
  video.crossOrigin = 'anonymous';
  video.src = src;
  const ready = await withTimeout(
    new Promise<boolean>((resolve) => {
      video.onloadeddata = () => resolve(true);
      video.onerror = () => resolve(false);
    }),
    15000,
    false,
  );
  const results: (string | null)[] = [];
  if (!ready || !video.videoWidth) return timesMs.map(() => null);
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = Math.round((width * video.videoHeight) / video.videoWidth);
  const ctx = canvas.getContext('2d');
  for (const t of timesMs) {
    const ok = await seek(video, Math.min(t / 1000, Math.max(0, video.duration - 0.05)));
    if (!ok || !ctx) {
      results.push(null);
      continue;
    }
    try {
      ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
      results.push(canvas.toDataURL('image/jpeg', 0.72));
    } catch {
      results.push(null);
    }
  }
  video.removeAttribute('src');
  video.load();
  return results;
}

// ---------------------------------------------------------------------------------------------------------
// Thumbnail cache (localStorage, bounded)
// ---------------------------------------------------------------------------------------------------------

const THUMBS_KEY = 'fanout.thumbs';
const THUMBS_MAX = 120;

type ThumbStore = Record<string, { url: string; at: number }>;

function readThumbs(): ThumbStore {
  try {
    return JSON.parse(localStorage.getItem(THUMBS_KEY) ?? '{}') as ThumbStore;
  } catch {
    return {};
  }
}

export function thumbKey(mediaId: string, timeMs: number): string {
  return `${mediaId}@${Math.round(timeMs)}`;
}

export function getThumb(key: string): string | null {
  return readThumbs()[key]?.url ?? null;
}

export function putThumb(key: string, url: string) {
  const store = readThumbs();
  store[key] = { url, at: Date.now() };
  const keys = Object.keys(store);
  if (keys.length > THUMBS_MAX) {
    keys
      .sort((a, b) => (store[a]?.at ?? 0) - (store[b]?.at ?? 0))
      .slice(0, keys.length - THUMBS_MAX)
      .forEach((k) => delete store[k]);
  }
  try {
    localStorage.setItem(THUMBS_KEY, JSON.stringify(store));
  } catch {
    // Storage full – thumbnails are only a convenience.
  }
}

// ---------------------------------------------------------------------------------------------------------
// Local origin of uploaded media
// ---------------------------------------------------------------------------------------------------------

const LOCAL_KEY = 'fanout.localMedia';

function readLocal(): Record<string, string> {
  try {
    return JSON.parse(localStorage.getItem(LOCAL_KEY) ?? '{}') as Record<string, string>;
  } catch {
    return {};
  }
}

export function rememberLocalMedia(mediaId: string, path: string) {
  const map = readLocal();
  map[mediaId] = path;
  const entries = Object.entries(map).slice(-200);
  try {
    localStorage.setItem(LOCAL_KEY, JSON.stringify(Object.fromEntries(entries)));
  } catch {
    // ignore
  }
}

/** The local file an uploaded media came from on this computer, if remembered. */
export function localMediaPath(mediaId: string): string | null {
  return readLocal()[mediaId] ?? null;
}

/**
 * URL for playing a post's media: the original local file if it still exists, otherwise a copy downloaded
 * once into the app cache.
 */
export async function mediaPlaybackSrc(media: Media): Promise<string> {
  const local = readLocal()[media.id];
  if (local) {
    try {
      return await localSrc(local);
    } catch {
      // File moved or deleted – fall back to the Hub copy.
    }
  }
  const ext = fileExt(media.filename) || 'bin';
  const path = await files.cacheMedia(hub.mediaContentPath(media.id), `${media.id}.${ext}`);
  return convertFileSrc(path);
}

/** Loads Hub bytes as an object URL (images, audio, fonts). The caller revokes it. */
export async function blobUrl(path: string, type?: string): Promise<string> {
  const bytes = await files.bytes(path);
  return URL.createObjectURL(new Blob([bytes], type ? { type } : undefined));
}

const blobCache = new Map<string, Promise<string>>();

/** Like `blobUrl`, but shared and kept for the session (covers and previews shown in many places). */
export function cachedBlobUrl(path: string, type?: string): Promise<string> {
  let entry = blobCache.get(path);
  if (!entry) {
    entry = blobUrl(path, type);
    entry.catch(() => blobCache.delete(path));
    blobCache.set(path, entry);
  }
  return entry;
}
