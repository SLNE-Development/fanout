# Fanout project format (for `render_project`)

A project is an edit decision list (JSON, `version: 1`). The same format is stored on the Hub with a post and
opened in the Studio editor, so keep it tidy.

## Rules

- `video` clips play one after another on the **main timeline**. `in_ms`/`out_ms` are times **in the source
  file**; `speed` 0.25–4 (default 1).
- Overlay, audio, subtitle and marker times are relative to the **start of the main timeline**.
- `intro` / `outro` are joined around the finished main part with hard cuts; they get no overlays, music,
  subtitles or watermark.
- Rectangles, crops and zoom centres are **normalised** (0..1 of the frame). A crop window keeps its size
  (`w`, `h` constant across keyframes) – that is how 16:9 → 9:16 reframing works (`w = 0.316`, `h = 1` for a
  centred 9:16 slice of a 16:9 frame; move `x` with the speaker).
- `zoom.scale` 1–5. `easing: hold` = punch-in at that moment (jump-cut zoom), `smooth`/`linear` = gradual.
- Sources: `{"kind":"path","path":"<absolute path in an allowed folder>"}`. `asset`/`media` ids from the Hub
  must be downloaded first – the local renderer only reads local files.
- `audio[].role`: `music` (ducked under speech when `duck: true`), `voice` (narration, also triggers ducking),
  `sfx`. `gain_db` negative for music (−12 … −18 is typical under speech).
- `audio_fx.loudness_lufs` defaults to −14 (all platforms); `denoise` / `dereverb` for phone recordings.
- `subtitles.burn_in: true` burns the cues in: `render_project` writes an ASS file from `cues` (timeline times,
  words with times for karaoke) and `style` (`font`, `font_size`, `primary_color`, `highlight_color`,
  `outline_color`, `outline_width`, `bold`, `uppercase`, `karaoke_mode` none|karaoke|word_highlight|word_pop,
  `position` bottom|center|top, `margin_v` 0–1, `max_chars_per_line`, `max_lines`, `background_box`). It burns
  them in for `shorts`/`reels`/`tiktok`/`master`/`preview`; for `youtube` only with
  `burn_in_presets: {"youtube": true}` (long-form gets a caption file instead). `make_video` fills this for you.
- `markers` are notes for the editor (`beat`, `cut_suggestion`, `filler`, `silence`, `highlight`) and do not
  change the render.

Render a `preview` first (small, fast), look at it with `media_frames`, then render the platform preset:
`youtube` (canvas size), `shorts`, `reels`, `tiktok` (1080×1920), `master`.

## Example: 9:16 short from a 16:9 interview with music and a logo

```json
{
  "version": 1,
  "canvas": { "width": 1080, "height": 1920, "fps": 30 },
  "video": [
    {
      "id": "c1",
      "source": { "kind": "path", "path": "/Users/me/Videos/interview.mp4" },
      "in_ms": 61000, "out_ms": 79500, "speed": 1, "volume": 1,
      "crop": [
        { "at_ms": 61000, "x": 0.30, "y": 0, "w": 0.316, "h": 1 },
        { "at_ms": 70000, "x": 0.36, "y": 0, "w": 0.316, "h": 1 }
      ],
      "zoom": [ { "at_ms": 66000, "scale": 1.2, "center_x": 0.5, "center_y": 0.4, "easing": "hold" } ]
    },
    {
      "id": "c2",
      "source": { "kind": "path", "path": "/Users/me/Videos/interview.mp4" },
      "in_ms": 122000, "out_ms": 131000, "speed": 1, "volume": 1,
      "crop": [ { "at_ms": 122000, "x": 0.34, "y": 0, "w": 0.316, "h": 1 } ],
      "transition_in": { "kind": "crossfade", "duration_ms": 300 }
    }
  ],
  "overlays": [
    {
      "id": "hook", "kind": "text", "start_ms": 0, "end_ms": 2500,
      "rect": { "x": 0.08, "y": 0.12, "w": 0.84, "h": 0.12 }, "opacity": 1, "fade_ms": 150,
      "text": { "text": "3 Fehler, die jeder macht", "font_size": 72, "color": "#FFFFFF", "box_color": "#000000AA", "align": "center" }
    }
  ],
  "audio": [
    {
      "id": "music", "source": { "kind": "path", "path": "/Users/me/Videos/musik.wav" }, "role": "music",
      "start_ms": 0, "in_ms": 0, "out_ms": 27500, "gain_db": -16, "duck": true, "fade_in_ms": 300, "fade_out_ms": 1200
    }
  ],
  "watermark": { "source": { "kind": "path", "path": "/Users/me/Videos/logo.png" }, "position": "top_right", "opacity": 0.8, "size": 0.15, "margin": 0.03 },
  "audio_fx": { "loudness_lufs": -14, "denoise": false, "dereverb": false },
  "markers": [ { "at_ms": 0, "kind": "highlight" } ]
}
```
