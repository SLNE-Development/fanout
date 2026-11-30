/**
 * Shared loader for MediaPipe Tasks Vision (WebAssembly in the webview), used by auto-reframe face tracking
 * and the thumbnail generator.
 *
 * Everything is local, nothing is fetched from the internet:
 * - the JavaScript API and the WebAssembly runtime come from the npm package `@mediapipe/tasks-vision` and are
 *   bundled by Vite (the `.wasm`/loader are emitted as hashed build assets next to the app),
 * - the models live in `public/mediapipe/models/` (licences and checksums in `public/mediapipe/NOTICE.md`).
 *
 * The package is imported lazily, so the runtime is only loaded when a feature actually needs it. Detector and
 * segmenter are singletons; a failed creation is forgotten so the next call can retry.
 */
import type { FaceDetector, ImageSegmenter } from '@mediapipe/tasks-vision';
import wasmLoaderPath from '@mediapipe/tasks-vision/vision_wasm_internal.js?url';
import wasmBinaryPath from '@mediapipe/tasks-vision/vision_wasm_internal.wasm?url';

const MODELS = `${import.meta.env.BASE_URL}mediapipe/models/`;
export const MODEL_PATHS = {
  faces: `${MODELS}blaze_face_short_range.tflite`,
  segmenter: `${MODELS}selfie_segmenter.tflite`,
} as const;

const fileset = { wasmLoaderPath, wasmBinaryPath };

let guarded = false;
/**
 * The MediaPipe web runtime contains a usage logger that posts to `odml.pa.googleapis.com`. The app's content
 * security policy already blocks it; this guard makes sure it never leaves the machine, even in dev setups.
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

function lazy<T>(create: () => Promise<T>): () => Promise<T> {
  let promise: Promise<T> | null = null;
  return () => {
    blockTelemetry();
    if (!promise) {
      promise = create();
      promise.catch(() => {
        promise = null;
      });
    }
    return promise;
  };
}

/** BlazeFace (short range) face detector, image mode. Rejects when the runtime or model cannot be loaded. */
export const loadFaceDetector: () => Promise<FaceDetector> = lazy(async () => {
  const { FaceDetector } = await import('@mediapipe/tasks-vision');
  return FaceDetector.createFromOptions(fileset, {
    baseOptions: { modelAssetPath: MODEL_PATHS.faces, delegate: 'CPU' },
    runningMode: 'IMAGE',
    minDetectionConfidence: 0.5,
  });
});

/** Selfie segmenter (person mask as confidence mask), image mode. Rejects when it cannot be loaded. */
export const loadImageSegmenter: () => Promise<ImageSegmenter> = lazy(async () => {
  const { ImageSegmenter } = await import('@mediapipe/tasks-vision');
  return ImageSegmenter.createFromOptions(fileset, {
    baseOptions: { modelAssetPath: MODEL_PATHS.segmenter, delegate: 'CPU' },
    runningMode: 'IMAGE',
    outputConfidenceMasks: true,
    outputCategoryMask: false,
  });
});
