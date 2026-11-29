/**
 * Live subtitle preview on top of the editor's player. Mirrors the ASS output of crates/transcribe: the same
 * line grouping (`layoutCues`), sizes in script pixels scaled to the player, outline/box/shadow, position and
 * margins, and the word animations (fill, highlight, pop). The rendered preview remains the exact reference.
 */
import { convertFileSrc } from '@tauri-apps/api/core';
import { useEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import type { MediaSource } from '../../../../../lib/project';
import { useEditor, usePlayhead } from '../../EditorContext';
import { sourceKey } from '../../ops';
import { activeWord, displayAt, layoutCues } from './cues';
import { fullStyle, marginH, type FullStyle } from './style';

/** ASS font sizes are line heights; CSS sizes are em boxes (Arial: ascent + descent ≈ 1.15 em). */
const EM_PER_SIZE = 0.87;

const loadedFonts = new Map<string, Promise<string | null>>();

/** Loads a font file into the webview under a private family name. */
function useFontFamily(source: MediaSource | null | undefined, fallback: string): string {
  const { resolve } = useEditor();
  const [family, setFamily] = useState<string | null>(null);
  const key = source ? sourceKey(source) : null;
  useEffect(() => {
    if (!source || !key) return setFamily(null);
    let current = true;
    let p = loadedFonts.get(key);
    if (!p) {
      const name = `fanout-sub-${loadedFonts.size + 1}`;
      p = resolve(source)
        .then(async (path) => {
          const face = new FontFace(name, `url("${convertFileSrc(path)}")`);
          document.fonts.add(await face.load());
          return name;
        })
        .catch(() => null);
      loadedFonts.set(key, p);
    }
    void p.then((n) => current && setFamily(n));
    return () => {
      current = false;
    };
    // The source object changes identity on every edit; its key does not.
  }, [key, resolve]);
  return family ? `"${family}", "${fallback}", sans-serif` : `"${fallback}", Arial, sans-serif`;
}

function textStyle(f: FullStyle, scale: number, family: string): CSSProperties {
  const ow = f.outline_width * scale;
  const sh = f.shadow * scale;
  const shadowColor = f.back_color;
  return {
    fontFamily: family,
    fontSize: f.font_size * EM_PER_SIZE * scale,
    lineHeight: `${f.font_size * scale}px`,
    fontWeight: f.bold ? 700 : 400,
    textTransform: f.uppercase ? 'uppercase' : undefined,
    color: f.primary_color,
    whiteSpace: 'pre',
    ...(f.background_box
      ? {}
      : {
          WebkitTextStroke: ow > 0 ? `${ow * 2}px ${f.outline_color}` : undefined,
          paintOrder: 'stroke fill',
          textShadow: sh > 0 ? `${sh}px ${sh}px 0 ${shadowColor}` : undefined,
        }),
  };
}

export function SubtitleOverlay() {
  const { project, clock, previewRender } = useEditor();
  const t = usePlayhead(clock);
  const ref = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(0);
  const subs = project.subtitles;
  const f = useMemo(() => fullStyle(subs?.style), [subs?.style]);
  const family = useFontFamily(f.font_source, f.font);
  const layout = useMemo(() => layoutCues(subs?.cues ?? [], { maxChars: f.max_chars_per_line, maxLines: f.max_lines }), [subs?.cues, f.max_chars_per_line, f.max_lines]);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setHeight(el.clientHeight));
    ro.observe(el);
    setHeight(el.clientHeight);
    return () => ro.disconnect();
  }, []);

  const d = previewRender.src ? null : displayAt(layout, t);
  const { width: cw, height: ch } = project.canvas;
  const scale = height > 0 ? height / ch : 0;
  const margin = f.margin_v * ch * scale;
  const side = marginH(cw) * scale;
  const pos: CSSProperties =
    f.position === 'top' ? { top: margin } : f.position === 'center' ? { top: '50%', transform: 'translateY(-50%)' } : { bottom: margin };

  let index = -1;
  let since = 0;
  if (d && (f.karaoke_mode === 'word_highlight' || f.karaoke_mode === 'word_pop')) ({ index, since } = activeWord(d, t));
  const pad = f.outline_width * scale;

  return (
    <div ref={ref} className="pointer-events-none absolute inset-0 overflow-hidden" aria-hidden="true">
      {d && scale > 0 && (
        <div className="absolute flex flex-col items-center text-center" style={{ left: side, right: side, ...pos }}>
          {(() => {
            let wi = 0;
            return d.lines.map((line, li) => (
              <div key={li} style={textStyle(f, scale, family)}>
                <span
                  style={
                    f.background_box
                      ? // libass grows the box by the outline width on every side.
                        { background: f.back_color, boxShadow: `0 0 0 ${pad}px ${f.back_color}`, boxDecorationBreak: 'clone' }
                      : undefined
                  }
                >
                  {line.map((w, i) => {
                    const idx = wi++;
                    const spoken = f.karaoke_mode === 'karaoke' && t >= w.start_ms;
                    const current = idx === index;
                    const popScale = f.karaoke_mode === 'word_pop' && current ? (since < 120 ? 1.2 - 0.15 * (since / 120) : 1.05) : 1;
                    return (
                      <span key={i}>
                        {i > 0 ? ' ' : ''}
                        <span
                          style={{
                            color: spoken || current ? f.highlight_color : undefined,
                            display: popScale !== 1 ? 'inline-block' : undefined,
                            transform: popScale !== 1 ? `scale(${popScale})` : undefined,
                          }}
                        >
                          {w.text}
                        </span>
                      </span>
                    );
                  })}
                </span>
              </div>
            ));
          })()}
        </div>
      )}
    </div>
  );
}
