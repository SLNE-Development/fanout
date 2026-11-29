# Bundled MediaPipe files (local face detection and person segmentation)

Shipped with the Studio so auto-reframe and the thumbnail generator run offline; nothing is fetched at runtime.
All files are unmodified. Loader: `src/lib/vision.ts`.

| File | Source | Licence | Size | SHA-256 |
|---|---|---|---|---|
| `models/blaze_face_short_range.tflite` | `https://storage.googleapis.com/mediapipe-models/face_detector/blaze_face_short_range/float16/1/blaze_face_short_range.tflite` (MediaPipe BlazeFace Short Range) | Apache License 2.0 | 229 746 bytes | `b4578f35940bf5a1a655214a1cce5cab13eba73c1297cd78e1a04c2380b0152f` |
| `models/selfie_segmenter.tflite` | `https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_segmenter/float16/latest/selfie_segmenter.tflite` (MediaPipe Selfie Segmentation) | Apache License 2.0 | 249 537 bytes | `191ac9529ae506ee0beefa6b2c945a172dab9d07d1e802a290a4e4038226658b` |
| JS API `vision_bundle.mjs` | npm `@mediapipe/tasks-vision` 1.2.3 (pinned in `pnpm-lock.yaml`), bundled by Vite from `node_modules` | Apache License 2.0 | 155 990 bytes | `fb0c02c296f44ce0cc324ba16bd646d8773eb4a7847db4019cc4d0430db7a9b5` |
| WebAssembly loader `wasm/vision_wasm_internal.js` | same package, emitted by Vite as a hashed asset | Apache License 2.0 | 336 624 bytes | `2aa5fd3fdd3d8208cd7587df0bb19fb6925c4ea16a76dd025aedc1f64d6a6309` |
| WebAssembly runtime `wasm/vision_wasm_internal.wasm` | same package, emitted by Vite as a hashed asset | Apache License 2.0 | 14 665 716 bytes | `225bc06c0f51a9cf31fea0e9e0b0243e9e01fb5ef332cc1a7fa6656dbdfdaabf` |

Copyright Google LLC / The MediaPipe Authors. Licensed under the Apache License, Version 2.0:
https://www.apache.org/licenses/LICENSE-2.0

The MediaPipe web runtime contains a usage logger that posts to `odml.pa.googleapis.com`. The Studio blocks it
twice: the content security policy only allows connections to the app itself, and `src/lib/vision.ts` rejects
requests to Google endpoints before they leave the webview.
