# Fanout Studio

Tauri desktop app (React + Vite in `src/`, Rust commands in `src-tauri/src/`). Overview of the whole project:
[`docs/roadmap/ARCHITECTURE.md`](../../docs/roadmap/ARCHITECTURE.md).

```sh
pnpm --filter @fanout/studio tauri dev   # the real app
pnpm --filter @fanout/studio test        # unit tests
pnpm --filter @fanout/studio build       # production web bundle (used by `tauri build`)
```

## Im Browser testen

For QA and UI work the Studio also runs in a normal browser – no Tauri window needed. In a dev build
(`vite`), when `window.__TAURI_INTERNALS__` is missing, `src/main.tsx` loads `src/dev/qaShim.ts`. The shim
replaces the Tauri IPC:

- **Hub commands** (`login`, `session`, `api`, `api_bytes`, `upload`, `cache_media`, …) go to the QA bridge
  `scripts/qa-bridge.mjs`, a small Node server that logs in at a **local** Hub through the normal login API
  and keeps the token in its memory (never in the OS keyring, never in the browser). It refuses every Hub that
  is not on `localhost`.
- **Local media work** is forwarded to the `fanout` CLI where it has an equivalent (probe, analysis, frames,
  render, transcription, subtitle export, cut suggestions, captions/chapters, music presets and renders,
  sound effects, model list). The rest (title variants, comment sentiment, highlights, B-roll keywords,
  sharpness, Claude setup) answers with realistic stubs.
- **Local files** are served by the bridge (`convertFileSrc` points at it, with range requests for video).
- **File dialogs** become an in-page list of the files in the bridge's test folder; save dialogs ask for a
  file name (in-page field) and write into `<qa-ordner>/files/exports`. **Drag & drop**: dropping a file whose name exists in the test
  folder works like a native drop; scripts can call `window.__qaDrop(['clip.mp4'])`.
- Events (`engine-progress`, `upload-progress`) come from the bridge as server-sent events.

Production builds never contain any of this: the import sits behind `import.meta.env.DEV`, which Vite
replaces with `false`, so the branch and the shim module are dropped (check with
`grep -r qa-bridge apps/studio/dist` – no hits).

### Start

1. A local Hub, e.g. `cargo run -p fanout-hub` with a dev database (env as in `.env.dev`). Debug builds accept
   `DEV_PLATFORM_API_BASE` to point the platform APIs at a local mock, so publishing can be tested.
2. The CLI: `cargo build -p fanout-cli --release` (the bridge finds `target/release/fanout(.exe)`; else
   `--cli <pfad>`). ffmpeg comes from the shared data folder (`fanout ffmpeg install`).
3. The bridge, with a folder of test media in `<qa-ordner>/files` (videos, images, music, fonts):

   ```sh
   pnpm --filter @fanout/studio qa:bridge -- --dir C:/temp/fanout-qa   # port 1430, --port to change
   ```

4. `pnpm --filter @fanout/studio dev` and open <http://localhost:1420> in a browser. Log in with a user of the
   local Hub (Hub-Adresse `http://localhost:<port>`).

The bridge keeps its engine settings in `<qa-ordner>/settings.json` and its cache in `<qa-ordner>/cache`, so it
never touches the real app's settings. Restarting the bridge forgets the login (sign in again).
`VITE_QA_BRIDGE` changes the bridge address the shim uses.
