/**
 * Local computer vision for the thumbnail editor through MediaPipe Tasks (WebAssembly, in the webview):
 * person segmentation (face cut-out) and, when its model is bundled, face detection for picking frames.
 *
 * Files live in `public/mediapipe/` (see NOTICE.txt there) and are loaded at runtime – nothing is fetched
 * from the internet:
 *
 *   vision_bundle.mjs, wasm/vision_wasm_internal.{js,wasm}   runtime (@mediapipe/tasks-vision)
 *   models/selfie_segmenter.tflite                            person mask (bundled with the AI tools)
 *   models/blaze_face_short_range.tflite                      faces (optional – the effects package adds it)
 *
 * Each part degrades on its own: without the face model frames are ranked by sharpness and interesting
 * moments only; without the runtime there is no cut-out.
 */

const BASE = `${import.meta.env.BASE_URL}mediapipe/`;
const PATHS = {
  bundle: `${BASE}vision_bundle.mjs`,
  loader: `${BASE}wasm/vision_wasm_internal.js`,
  binary: `${BASE}wasm/vision_wasm_internal.wasm`,
  segmenter: `${BASE}models/selfie_segmenter.tflite`,
  faces: `${BASE}models/blaze_face_short_range.tflite`,
};

// Minimal shapes of the MediaPipe API we use (the package itself is not a build dependency).
type WasmFileset = { wasmLoaderPath: string; wasmBinaryPath: string };
type MpMask = { width: number; height: number; getAsFloat32Array(): Float32Array; close(): void };
type SegmentResult = { confidenceMasks?: MpMask[]; close(): void };
type Segmenter = { segment(image: TexImageSource): SegmentResult; close(): void };
type Detection = { boundingBox?: { originX: number; originY: number; width: number; height: number }; categories: { score: number }[] };
type Detector = { detect(image: TexImageSource): { detections: Detection[] }; close(): void };
type TaskOptions = { baseOptions: { modelAssetPath: string; delegate?: 'CPU' | 'GPU' }; runningMode: 'IMAGE' };
type VisionModule = {
  ImageSegmenter: { createFromOptions(f: WasmFileset, o: TaskOptions & { outputConfidenceMasks: boolean; outputCategoryMask: boolean }): Promise<Segmenter> };
  FaceDetector: { createFromOptions(f: WasmFileset, o: TaskOptions & { minDetectionConfidence?: number }): Promise<Detector> };
};

export type FaceBox = { x: number; y: number; w: number; h: number; score: number };

async function exists(url: string): Promise<boolean> {
  try {
    const res = await fetch(url, { method: 'HEAD', cache: 'force-cache' });
    if (res.ok) return true;
    if (res.status !== 405) return false;
    // Some servers do not answer HEAD.
    const get = await fetch(url, { cache: 'force-cache' });
    return get.ok;
  } catch {
    return false;
  }
}

let modulePromise: Promise<VisionModule | null> | null = null;

function loadModule(): Promise<VisionModule | null> {
  modulePromise ??= (async () => {
    if (!(await exists(PATHS.bundle)) || !(await exists(PATHS.binary))) return null;
    try {
      return (await import(/* @vite-ignore */ PATHS.bundle)) as VisionModule;
    } catch {
      return null;
    }
  })();
  return modulePromise;
}

const fileset: WasmFileset = { wasmLoaderPath: PATHS.loader, wasmBinaryPath: PATHS.binary };

let segmenterPromise: Promise<Segmenter | null> | null = null;
let detectorPromise: Promise<Detector | null> | null = null;

function segmenter(): Promise<Segmenter | null> {
  segmenterPromise ??= (async () => {
    const mp = await loadModule();
    if (!mp || !(await exists(PATHS.segmenter))) return null;
    try {
      return await mp.ImageSegmenter.createFromOptions(fileset, {
        baseOptions: { modelAssetPath: PATHS.segmenter, delegate: 'CPU' },
        runningMode: 'IMAGE',
        outputConfidenceMasks: true,
        outputCategoryMask: false,
      });
    } catch {
      return null;
    }
  })();
  return segmenterPromise;
}

function detector(): Promise<Detector | null> {
  detectorPromise ??= (async () => {
    const mp = await loadModule();
    if (!mp || !(await exists(PATHS.faces))) return null;
    try {
      return await mp.FaceDetector.createFromOptions(fileset, {
        baseOptions: { modelAssetPath: PATHS.faces, delegate: 'CPU' },
        runningMode: 'IMAGE',
        minDetectionConfidence: 0.5,
      });
    } catch {
      return null;
    }
  })();
  return detectorPromise;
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
  let result: SegmentResult | null = null;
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
