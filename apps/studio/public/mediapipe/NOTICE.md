# Bundled MediaPipe files (auto-reframe face tracking)

Shipped with the Studio so face detection runs offline; nothing is fetched at runtime.

| File | Source | Licence |
|---|---|---|
| `blaze_face_short_range.tflite` (229 746 bytes, SHA-256 `b4578f35940bf5a1a655214a1cce5cab13eba73c1297cd78e1a04c2380b0152f`) | `https://storage.googleapis.com/mediapipe-models/face_detector/blaze_face_short_range/float16/1/blaze_face_short_range.tflite` | Apache License 2.0 (MediaPipe BlazeFace Short Range model card, 2021-06-09) |
| WebAssembly runtime (`vision_wasm_internal.js` / `.wasm`) | npm `@mediapipe/tasks-vision` (version pinned in `pnpm-lock.yaml`), bundled by Vite from `node_modules` | Apache License 2.0 |

Copyright Google LLC. Licensed under the Apache License, Version 2.0: https://www.apache.org/licenses/LICENSE-2.0

The MediaPipe web runtime contains a usage logger that posts to `odml.pa.googleapis.com`. The Studio blocks it
twice: the content security policy only allows connections to the app itself, and `faceTracker.ts` rejects
requests to Google endpoints before they leave the webview.
