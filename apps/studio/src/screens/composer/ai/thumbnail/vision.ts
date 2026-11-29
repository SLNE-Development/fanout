/**
 * Local computer vision for the thumbnail editor through MediaPipe Tasks (WebAssembly, in the webview):
 * person segmentation (face cut-out) and face detection for picking frames.
 *
 * Runtime and models are loaded by the shared `lib/vision` module (WebAssembly bundled by Vite from
 * `@mediapipe/tasks-vision`, models in `public/mediapipe/models/`) – nothing is fetched from the internet.
 * Each part degrades on its own: if a model fails to load, frames are ranked by sharpness and interesting
 * moments only, or there is no cut-out.
 */
import type { FaceDetector, ImageSegmenter, ImageSegmenterResult } from '@mediapipe/tasks-vision';
import { loadFaceDetector, loadImageSegmenter } from '../../../../lib/vision';

export type FaceBox = { x: number; y: number; w: number; h: number; score: number };

function segmenter(): Promise<ImageSegmenter | null> {
  return loadImageSegmenter().catch(() => null);
}

function detector(): Promise<FaceDetector | null> {
  return loadFaceDetector().catch(() => null);
}

/** Which vision features this installation has. */
export async function visionSupport(): Promise<{ cutout: boolean; faces: boolean }> {
  const [s, d] = await Promise.all([segmenter(), detector()]);
  return { cutout: !!s, faces: !!d };
}

/** Faces in an image (normalised 0..1 boxes, best first), or null when face detection is not available. */
export async function detectFaces(image: HTMLImageElement | HTMLCanvasElement): Promise<FaceBox[] | null> {
  const d = await detector();
  if (!d) return null;
  const w = image instanceof HTMLImageElement ? image.naturalWidth : image.width;
  const h = image instanceof HTMLImageElement ? image.naturalHeight : image.height;
  if (!w || !h) return [];
  try {
    return d
      .detect(image)
      .detections.filter((x) => x.boundingBox)
      .map((x) => ({ x: x.boundingBox!.originX / w, y: x.boundingBox!.originY / h, w: x.boundingBox!.width / w, h: x.boundingBox!.height / h, score: x.categories[0]?.score ?? 0 }))
      .sort((a, b) => b.w * b.h * b.score - a.w * a.h * a.score);
  } catch {
    return [];
  }
}

/**
 * Person mask of an image as a canvas of the image's size (white = person, alpha = confidence), or null when
 * segmentation is not available.
 */
export async function personMask(image: HTMLImageElement | HTMLCanvasElement): Promise<HTMLCanvasElement | null> {
  const s = await segmenter();
  if (!s) return null;
  let result: ImageSegmenterResult | null = null;
  try {
    result = s.segment(image);
    const mask = result.confidenceMasks?.[0];
    if (!mask) return null;
    const values = mask.getAsFloat32Array();
    const small = document.createElement('canvas');
    small.width = mask.width;
    small.height = mask.height;
    const ctx = small.getContext('2d');
    if (!ctx) return null;
    const data = ctx.createImageData(mask.width, mask.height);
    for (let i = 0; i < values.length; i++) {
      // Soft edge: map confidence 0.35..0.75 to 0..255.
      const a = Math.max(0, Math.min(1, ((values[i] ?? 0) - 0.35) / 0.4));
      data.data[i * 4] = 255;
      data.data[i * 4 + 1] = 255;
      data.data[i * 4 + 2] = 255;
      data.data[i * 4 + 3] = Math.round(a * 255);
    }
    ctx.putImageData(data, 0, 0);
    // Scale the (model-sized) mask up to the image with smoothing.
    const w = image instanceof HTMLImageElement ? image.naturalWidth : image.width;
    const h = image instanceof HTMLImageElement ? image.naturalHeight : image.height;
    const out = document.createElement('canvas');
    out.width = w;
    out.height = h;
    const octx = out.getContext('2d');
    if (!octx) return null;
    octx.imageSmoothingQuality = 'high';
    octx.drawImage(small, 0, 0, w, h);
    return out;
  } catch {
    return null;
  } finally {
    try {
      result?.close();
    } catch {
      // already released
    }
  }
}
