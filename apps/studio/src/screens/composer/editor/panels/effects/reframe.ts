/**
 * Auto-reframe without the panel: tracks the subject of every clip (faces, else motion) and writes crop paths
 * for a target canvas. Used by the "Effekte" panel, long → shorts and "Aus Clips erstellen".
 * Everything runs locally in the WebView; the face detector is loaded on first use.
 */
import type { Trust } from '../../../../../lib/engine';
import type { CropKeyframe, MediaSource, Project } from '../../../../../lib/project';
import { sourceKey } from '../../ops';
import { playableSrc } from '../../resolve';
import { cropPathFromSamples, sampleTimes } from './cropPath';
import type { TrackResult } from './faceTracker';
import { cropSize, fitKeyframesToClip } from './keyframes';

/** Tracking results per clip range, kept for the session so re-running with another format is instant. */
const trackCache = new Map<string, TrackResult>();

export type ReframeResult = { id: string | undefined; index: number; in_ms: number; out_ms: number; crop: CropKeyframe[] };

export type ReframeOptions = {
  trust: Trust;
  /** Target canvas; `null` keeps the project's canvas (only the crop paths change). */
  size: { w: number; h: number } | null;
  /** Clip indices to reframe (default: all). */
  indices?: number[];
  /** Scene cuts of a source (ms, source time): the crop jumps there instead of panning. */
  scenesFor?: (source: MediaSource) => number[];
  signal?: AbortSignal;
  onProgress?: (fraction: number) => void;
};

export type ReframeRun = { project: Project; results: ReframeResult[]; faces: number; frames: number; sameAspect: number };

/** Sets the canvas (when a format was chosen) and the crop paths, matched to clips by id. */
export function applyReframe(p: Project, results: ReframeResult[], size: { w: number; h: number } | null): Project {
  const video = (p.video ?? []).map((clip, i) => {
    const r = results.find((x) => (x.id ? x.id === clip.id : x.index === i));
    if (!r || !r.crop.length) return clip;
    // The clip may have been trimmed while the tracker ran.
    return fitKeyframesToClip({ ...clip, crop: r.crop });
  });
  const canvas = size ? { ...p.canvas, width: size.w, height: size.h } : p.canvas;
  return { ...p, canvas, video };
}

/** Tracks the clips and returns the reframed project plus what was found. */
export async function reframeProject(project: Project, opts: ReframeOptions): Promise<ReframeRun> {
  const clips = project.video ?? [];
  const indices = opts.indices ?? clips.map((_, i) => i);
  const targetAspect = opts.size ? opts.size.w / opts.size.h : project.canvas.width / project.canvas.height;
  const results: ReframeResult[] = [];
  let faces = 0;
  let frames = 0;
  let sameAspect = 0;
  for (const [n, index] of indices.entries()) {
    const clip = clips[index];
    if (!clip) continue;
    const key = `${sourceKey(clip.source)}|${clip.in_ms}|${clip.out_ms}`;
    let tracked = trackCache.get(key);
    if (!tracked) {
      const url = await playableSrc(clip.source, opts.trust);
      // Loaded on first use: the face detector (WebAssembly, ~15 MB) stays out of the start-up bundle.
      const { trackSubject } = await import('./faceTracker');
      tracked = await trackSubject(url, sampleTimes(clip.in_ms, clip.out_ms, 6), { signal: opts.signal, onProgress: (f) => opts.onProgress?.((n + f) / indices.length) });
      trackCache.set(key, tracked);
    }
    opts.onProgress?.((n + 1) / indices.length);
    const crop = cropSize(tracked.aspect, targetAspect);
    if (crop.w > 0.995 && crop.h > 0.995) {
      sameAspect++;
      continue;
    }
    faces += tracked.faces;
    frames += tracked.samples.length;
    const cuts = opts.scenesFor?.(clip.source) ?? [];
    results.push({ id: clip.id, index, in_ms: clip.in_ms, out_ms: clip.out_ms, crop: cropPathFromSamples(tracked.samples, { ...crop, inMs: clip.in_ms, outMs: clip.out_ms, cuts }) });
  }
  return { project: applyReframe(project, results, opts.size), results, faces, frames, sameAspect };
}

/**
 * Integration contract (screens/composer/ai/integrations.ts): reframes every clip of `project` for a
 * `width`×`height` canvas, following faces or motion.
 */
export async function autoReframe(
  project: Project,
  opts: { width: number; height: number; trust: Trust; signal?: AbortSignal; onProgress?: (fraction: number) => void; scenesFor?: (source: MediaSource) => number[] },
): Promise<Project> {
  const run = await reframeProject(project, { trust: opts.trust, size: { w: opts.width, h: opts.height }, signal: opts.signal, onProgress: opts.onProgress, scenesFor: opts.scenesFor });
  return run.project;
}
