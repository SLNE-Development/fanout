/**
 * Turns project sources into local files for the engine and the preview player.
 *
 * - `path`: used as is (the engine's source policy decides whether it may be read).
 * - `media`: the original file on this computer if it is still there and allowed, else a copy downloaded
 *   once into the app cache.
 * - `asset`: downloaded once into the app cache (intro/outro, logos, music from the asset library).
 */
import { convertFileSrc } from '@tauri-apps/api/core';
import { media as engineMedia, type Trust } from '../../../lib/engine';
import { files, hub, type Asset } from '../../../lib/hub';
import { fileExt, localMediaPath } from '../../../lib/media';
import type { MediaSource, Project } from '../../../lib/project';
import { sourceKey } from './ops';

const names = new Map<string, string>();

/** File names (for the extension of cached copies) of media and assets the editor has seen. */
export function rememberName(source: MediaSource, filename: string) {
  if (source.kind !== 'path') names.set(sourceKey(source), filename);
}

export function rememberAssets(assets: Asset[]) {
  for (const a of assets) names.set(`asset:${a.id}`, a.name.includes('.') ? a.name : `${a.name}.${extFor(a.content_type)}`);
}

function extFor(contentType: string): string {
  const map: Record<string, string> = {
    'video/mp4': 'mp4',
    'video/quicktime': 'mov',
    'video/webm': 'webm',
    'audio/mpeg': 'mp3',
    'audio/mp4': 'm4a',
    'audio/aac': 'aac',
    'audio/wav': 'wav',
    'audio/x-wav': 'wav',
    'audio/ogg': 'ogg',
    'audio/flac': 'flac',
    'image/png': 'png',
    'image/jpeg': 'jpg',
    'image/webp': 'webp',
    'image/gif': 'gif',
  };
  return map[contentType] ?? 'bin';
}

const resolved = new Map<string, Promise<string>>();

async function resolveUncached(source: MediaSource, trust: Trust): Promise<string> {
  if (source.kind === 'path') return source.path;
  const name = names.get(sourceKey(source));
  if (source.kind === 'media') {
    const local = localMediaPath(source.id);
    if (local) {
      try {
        // Probing checks that the file still exists and that the source policy allows it.
        await engineMedia.probe(local, trust);
        return local;
      } catch {
        // Moved, deleted or not allowed – use the Hub copy.
      }
    }
    return files.cacheMedia(hub.mediaContentPath(source.id), `${source.id}.${(name && fileExt(name)) || 'mp4'}`);
  }
  return files.cacheMedia(hub.assetContentPath(source.id), `asset-${source.id}.${(name && fileExt(name)) || 'bin'}`);
}

/** Local path of a source (downloads Hub media/assets once per session and cache). */
export function resolveSource(source: MediaSource, trust: Trust): Promise<string> {
  const key = `${trust}|${sourceKey(source)}`;
  let entry = resolved.get(key);
  if (!entry) {
    entry = resolveUncached(source, trust);
    entry.catch(() => resolved.delete(key));
    resolved.set(key, entry);
  }
  return entry;
}

/** A URL the webview can play/show for a source (the Rust side applies the project's source policy). */
export async function playableSrc(source: MediaSource, trust: Trust): Promise<string> {
  const path = await resolveSource(source, trust);
  await files.registerLocal(path, trust);
  return convertFileSrc(path);
}

/** Copy of the project where every source is a local path (what the renderer needs). */
export async function resolveProject(p: Project, trust: Trust): Promise<Project> {
  const next = structuredClone(p);
  const fix = async (s: MediaSource): Promise<MediaSource> => ({ kind: 'path', path: await resolveSource(s, trust) });
  next.video = await Promise.all((next.video ?? []).map(async (c) => ({ ...c, source: await fix(c.source) })));
  next.overlays = await Promise.all((next.overlays ?? []).map(async (o) => (o.source ? { ...o, source: await fix(o.source) } : o)));
  next.audio = await Promise.all((next.audio ?? []).map(async (a) => ({ ...a, source: await fix(a.source) })));
  if (next.intro) next.intro = { ...next.intro, source: await fix(next.intro.source) };
  if (next.outro) next.outro = { ...next.outro, source: await fix(next.outro.source) };
  if (next.watermark) next.watermark = { ...next.watermark, source: await fix(next.watermark.source) };
  return next;
}
