/**
 * Subject tracking for auto-reframe, entirely on this computer: frames are decoded by a hidden `<video>`
 * element, faces are found with MediaPipe's BlazeFace (short range) detector running as WebAssembly in the
 * webview, and frames without a face fall back to the centre of motion (frame differencing).
 *
 * Nothing is downloaded at runtime: the WebAssembly files come from the `@mediapipe/tasks-vision` package and
 * are bundled by Vite, the model lives in `public/mediapipe/` (see the README there for licences).
 */
import { FaceDetector } from '@mediapipe/tasks-vision';
import wasmLoaderPath from '@mediapipe/tasks-vision/vision_wasm_internal.js?url';
import wasmBinaryPath from '@mediapipe/tasks-vision/vision_wasm_internal.wasm?url';
import { motionCentre, pickFace, type FrameSample } from './cropPath';

const MODEL_PATH = `${import.meta.env.BASE_URL}mediapipe/blaze_face_short_range.tflite`;
/** Width of the analysed frames; BlazeFace works on 128 px input, so more only costs time. */
const FRAME_W = 320;
const MOTION_W = 64;

let guarded = false;
/**
 * The MediaPipe web runtime contains a usage logger that posts to a Google endpoint. The app's content
 * security policy already blocks it; this guard makes sure it never leaves the machine even in dev setups.
 */
function blockTelemetry() {
  if (guarded || typeof window === 'undefined') return;
  guarded = true;
  const original = window.fetch.bind(window);
  window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    if (/^https?:\/\/[^/]*googleapis\.com/i.test(url)) return Promise.reject(new TypeError('blocked: no network for local AI'));
    return original(input, init);
  };
}

let detector: Promise<FaceDetector> | null = null;

export function loadFaceDetector(): Promise<FaceDetector> {
  blockTelemetry();
  if (!detector) {
    detector = FaceDetector.createFromOptions(
      { wasmLoaderPath, wasmBinaryPath },
      { baseOptions: { modelAssetPath: MODEL_PATH, delegate: 'CPU' }, runningMode: 'IMAGE', minDetectionConfidence: 0.5 },
    );
    detector.catch(() => {
      detector = null;
    });
  }
  return detector;
}

export class TrackingError extends Error {}

function once(el: HTMLMediaElement, event: string, timeoutMs: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const done = (fn: () => void) => {
      clearTimeout(timer);
      el.removeEventListener(event, ok);
      el.removeEventListener('error', bad);
      signal?.removeEventListener('abort', abort);
      fn();
    };
    const ok = () => done(resolve);
    const bad = () => done(() => reject(new TrackingError('Das Video lässt sich nicht lesen.')));
    const abort = () => done(() => reject(new DOMException('Abgebrochen', 'AbortError')));
    const timer = setTimeout(() => done(() => reject(new TrackingError('Das Video reagiert nicht.'))), timeoutMs);
    el.addEventListener(event, ok);
    el.addEventListener('error', bad);
    signal?.addEventListener('abort', abort);
  });
}

export type TrackResult = { samples: FrameSample[]; aspect: number; faces: number };

/**
 * Samples the video at `times` (source ms) and returns the subject position per frame plus the display aspect
 * ratio of the video.
 */
export async function trackSubject(url: string, times: number[], opts: { signal?: AbortSignal; onProgress?: (fraction: number) => void } = {}): Promise<TrackResult> {
  const face = await loadFaceDetector();
  const video = document.createElement('video');
  // The asset protocol answers with CORS headers; without this the canvas would be tainted.
  video.crossOrigin = 'anonymous';
  video.muted = true;
  video.preload = 'auto';
  video.playsInline = true;
  try {
    const meta = once(video, 'loadeddata', 20_000, opts.signal);
    video.src = url;
    await meta;
    const vw = video.videoWidth;
    const vh = video.videoHeight;
    if (!vw || !vh) throw new TrackingError('Das Video hat kein Bild.');
    const aspect = vw / vh;
    const w = aspect >= 1 ? FRAME_W : Math.round(FRAME_W * aspect);
    const h = aspect >= 1 ? Math.round(FRAME_W / aspect) : FRAME_W;
    const canvas = document.createElement('canvas');
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    const mh = Math.max(1, Math.round(MOTION_W / aspect));
    const small = document.createElement('canvas');
    small.width = MOTION_W;
    small.height = mh;
    const sctx = small.getContext('2d', { willReadFrequently: true });
    if (!ctx || !sctx) throw new TrackingError('Bildverarbeitung nicht verfügbar.');

    const samples: FrameSample[] = [];
    let prevGray: Uint8ClampedArray | null = null;
    let prevT = -Infinity;
    let prevPos: { x: number; y: number } | null = null;
    let faces = 0;
    for (let i = 0; i < times.length; i++) {
      if (opts.signal?.aborted) throw new DOMException('Abgebrochen', 'AbortError');
      const t = times[i]!;
      const seeked = once(video, 'seeked', 5000, opts.signal);
      video.currentTime = t / 1000;
      await seeked;
      ctx.drawImage(video, 0, 0, w, h);
      const result = face.detect(canvas);
      const found = result.detections
        .filter((d) => d.boundingBox)
        .map((d) => ({
          x: d.boundingBox!.originX / w,
          y: d.boundingBox!.originY / h,
          w: d.boundingBox!.width / w,
          h: d.boundingBox!.height / h,
          score: d.categories[0]?.score ?? 0,
        }));
      let pos = pickFace(found, prevPos);
      let source: FrameSample['source'] = pos ? 'face' : 'none';
      sctx.drawImage(canvas, 0, 0, MOTION_W, mh);
      const rgba = sctx.getImageData(0, 0, MOTION_W, mh).data;
      const gray = new Uint8ClampedArray(MOTION_W * mh);
      for (let p = 0; p < gray.length; p++) gray[p] = (rgba[p * 4]! * 77 + rgba[p * 4 + 1]! * 150 + rgba[p * 4 + 2]! * 29) >> 8;
      if (!pos && prevGray && t - prevT <= 1000) {
        pos = motionCentre(prevGray, gray, MOTION_W, mh);
        if (pos) source = 'motion';
      }
      if (source === 'face') faces++;
      prevGray = gray;
      prevT = t;
      if (pos) prevPos = pos;
      samples.push({ t, x: pos?.x ?? null, y: pos?.y ?? null, source });
      opts.onProgress?.((i + 1) / times.length);
      // Let the UI breathe between frames.
      if (i % 8 === 7) await new Promise((r) => setTimeout(r, 0));
    }
    return { samples, aspect, faces };
  } finally {
    video.removeAttribute('src');
    video.load();
  }
}
