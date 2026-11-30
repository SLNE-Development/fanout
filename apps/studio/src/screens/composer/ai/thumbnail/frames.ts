/**
 * Finds good thumbnail frames in a video: candidates from interesting moments and scene changes (media
 * analysis) plus an even spread, each rated by sharpness, exposure and – when face detection is available –
 * how prominent a face is. All local: frames come from ffmpeg (engine), rating runs on a small canvas.
 */
import { convertFileSrc } from '@tauri-apps/api/core';
import { media as engineMedia, type Analysis, type JobProgress } from '../../../../lib/engine';
import { detectFaces, type FaceBox } from './vision';

export type FrameCandidate = {
  at_ms: number;
  /** Local frame file (asset-protocol path) at preview size. */
  path: string;
  src: string;
  sharpness: number;
  brightness: number;
  contrast: number;
  /** Faces when detection ran; null = not available. */
  faces: FaceBox[] | null;
  moment: number;
  score: number;
};

/** Variance of the 4-neighbour Laplacian on a grey image (same measure as crates/media `laplacian_variance`). */
export function laplacianVariance(gray: Float32Array | number[], w: number, h: number): number {
  if (w < 3 || h < 3) return 0;
  let sum = 0;
  let sumSq = 0;
  let n = 0;
  for (let y = 1; y < h - 1; y++) {
    for (let x = 1; x < w - 1; x++) {
      const i = y * w + x;
      const v = 4 * gray[i]! - gray[i - 1]! - gray[i + 1]! - gray[i - w]! - gray[i + w]!;
      sum += v;
      sumSq += v * v;
      n++;
    }
  }
  const mean = sum / n;
  return sumSq / n - mean * mean;
}

/** Mean and standard deviation (0..255). */
export function meanStd(gray: Float32Array | number[]): { mean: number; std: number } {
  let sum = 0;
  let sumSq = 0;
  for (let i = 0; i < gray.length; i++) {
    sum += gray[i]!;
    sumSq += gray[i]! * gray[i]!;
  }
  const mean = sum / Math.max(1, gray.length);
  return { mean, std: Math.sqrt(Math.max(0, sumSq / Math.max(1, gray.length) - mean * mean)) };
}

export function grayOf(image: CanvasImageSource, srcW: number, srcH: number, width = 320): { gray: Float32Array; w: number; h: number } | null {
  const w = Math.min(width, srcW);
  const h = Math.max(1, Math.round((srcH * w) / srcW));
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return null;
  ctx.drawImage(image, 0, 0, w, h);
  const px = ctx.getImageData(0, 0, w, h).data;
  const gray = new Float32Array(w * h);
  for (let i = 0; i < gray.length; i++) gray[i] = 0.299 * px[i * 4]! + 0.587 * px[i * 4 + 1]! + 0.114 * px[i * 4 + 2]!;
  return { gray, w, h };
}

/**
 * Score 0..1: sharpness (log scale, < 50 blurry, > 300 crisp), exposure (not too dark/bright), contrast,
 * faces (a clear face of a decent size is what makes thumbnails work) and the analysis' moment score.
 */
export function rateFrame(f: Pick<FrameCandidate, 'sharpness' | 'brightness' | 'contrast' | 'faces' | 'moment'>): number {
  const sharp = Math.max(0, Math.min(1, (Math.log10(Math.max(1, f.sharpness)) - Math.log10(30)) / (Math.log10(600) - Math.log10(30))));
  const exposure = 1 - Math.min(1, Math.abs(f.brightness - 120) / 110);
  const contrast = Math.min(1, f.contrast / 60);
  if (f.faces === null) return 0.55 * sharp + 0.15 * exposure + 0.1 * contrast + 0.2 * f.moment;
  const face = f.faces[0];
  // Faces covering 3–25 % of the frame are ideal; tiny or cut-off ones count less.
  const area = face ? face.w * face.h : 0;
  const faceScore = face ? Math.min(1, area / 0.03) * (area > 0.35 ? 0.7 : 1) * Math.min(1, face.score / 0.8) : 0;
  return 0.4 * sharp + 0.1 * exposure + 0.1 * contrast + 0.3 * faceScore + 0.1 * f.moment;
}

/** Candidate times: interesting moments, just after scene changes, plus an even spread (deduplicated). */
export function candidateTimes(durationMs: number, analysis: Analysis | null, count = 24): { at: number; moment: number }[] {
  const lo = Math.min(1000, durationMs * 0.03);
  const hi = Math.max(lo, durationMs - Math.min(1000, durationMs * 0.03));
  const out: { at: number; moment: number }[] = [];
  for (const m of analysis?.moments ?? []) out.push({ at: (m.start_ms + m.end_ms) / 2, moment: m.score });
  for (const s of (analysis?.scenes ?? []).slice(0, 30)) out.push({ at: s.at_ms + 600, moment: 0.3 });
  for (let i = 0; i < count; i++) out.push({ at: lo + ((hi - lo) * (i + 0.5)) / count, moment: 0 });
  const sorted = out.filter((c) => c.at >= lo && c.at <= hi).sort((a, b) => a.at - b.at);
  const merged: { at: number; moment: number }[] = [];
  for (const c of sorted) {
    const prev = merged[merged.length - 1];
    if (prev && c.at - prev.at < Math.max(800, durationMs / 200)) prev.moment = Math.max(prev.moment, c.moment);
    else merged.push({ at: Math.round(c.at), moment: c.moment });
  }
  return merged.slice(0, 60);
}

/** Best `n` frames, at least `minGapMs` apart. */
export function pickBest(frames: FrameCandidate[], n: number, minGapMs: number): FrameCandidate[] {
  const out: FrameCandidate[] = [];
  for (const f of [...frames].sort((a, b) => b.score - a.score)) {
    if (out.every((o) => Math.abs(o.at_ms - f.at_ms) >= minGapMs)) out.push(f);
    if (out.length >= n) break;
  }
  return out;
}

export function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('Bild konnte nicht geladen werden.'));
    img.src = src;
  });
}

export type FindProgress = { stage: 'analyse' | 'frames' | 'rate'; fraction: number };

/**
 * Rated candidates of a local video file. `analyse` runs the media analysis first (moments, scenes) – slower,
 * but finds the lively parts of long videos.
 */
export async function findFrames(
  path: string,
  durationMs: number,
  { analyse = true, onProgress, signal }: { analyse?: boolean; onProgress?: (p: FindProgress) => void; signal?: { cancelled: boolean } } = {},
): Promise<FrameCandidate[]> {
  let analysis: Analysis | null = null;
  if (analyse) {
    try {
      const job = engineMedia.analyze(path, 'trusted', (p: JobProgress) => onProgress?.({ stage: 'analyse', fraction: p.fraction }));
      analysis = await job.promise;
    } catch {
      // Without analysis the even spread still works.
    }
  }
  if (signal?.cancelled) return [];
  const times = candidateTimes(durationMs, analysis);
  onProgress?.({ stage: 'frames', fraction: 0 });
  const paths: (string | null)[] = [];
  for (let i = 0; i < times.length; i += 12) {
    const chunk = await engineMedia.frames(path, times.slice(i, i + 12).map((t) => t.at), 'trusted', 640);
    paths.push(...chunk);
    onProgress?.({ stage: 'frames', fraction: Math.min(1, (i + 12) / times.length) });
    if (signal?.cancelled) return [];
  }
  const out: FrameCandidate[] = [];
  for (let i = 0; i < times.length; i++) {
    const p = paths[i];
    if (!p) continue;
    const src = convertFileSrc(p);
    try {
      const img = await loadImage(src);
      const g = grayOf(img, img.naturalWidth, img.naturalHeight);
      if (!g) continue;
      const { mean, std } = meanStd(g.gray);
      const faces = await detectFaces(img);
      const candidate = { at_ms: times[i]!.at, path: p, src, sharpness: laplacianVariance(g.gray, g.w, g.h), brightness: mean, contrast: std, faces, moment: times[i]!.moment, score: 0 };
      candidate.score = rateFrame(candidate);
      out.push(candidate);
    } catch {
      // Skip frames the webview cannot read.
    }
    onProgress?.({ stage: 'rate', fraction: (i + 1) / times.length });
    if (signal?.cancelled) return [];
  }
  return out;
}
