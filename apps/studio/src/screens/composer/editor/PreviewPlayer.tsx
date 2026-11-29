import { Button } from '@fanout/ui/components/button';
import { Spinner } from '@fanout/ui/components/state';
import { cn } from '@fanout/ui/cn';
import { Film, X } from 'lucide-react';
import type { CSSProperties } from 'react';
import type { Corner } from '../../../lib/project';
import { useEditor } from './EditorContext';
import { sourceKey } from './ops';
import type { Playback } from './playback';
import { PreviewLayers } from './previewLayers';
import { SubtitleOverlay } from './panels/subtitles/SubtitleOverlay';
import { SAFE_ZONES } from './safeZones';

function watermarkStyle(position: Corner | undefined, size: number, margin: number, opacity: number): CSSProperties {
  const m = `${margin * 100}%`;
  const base: CSSProperties = { position: 'absolute', width: `${size * 100}%`, opacity };
  switch (position ?? 'bottom_right') {
    case 'top_left':
      return { ...base, top: m, left: m };
    case 'top_right':
      return { ...base, top: m, right: m };
    case 'bottom_left':
      return { ...base, bottom: m, left: m };
    case 'center':
      return { ...base, top: '50%', left: '50%', transform: 'translate(-50%, -50%)' };
    default:
      return { ...base, bottom: m, right: m };
  }
}

/**
 * The editor's preview: the live preview (source files with in/out mapping) or the rendered preview, with the
 * watermark and an optional overlay of the platform's interface areas.
 */
export function PreviewPlayer({ playback, urls }: { playback: Playback; urls: Record<string, string | undefined> }) {
  const { project, safeZone, previewRender } = useEditor();
  const { width, height } = project.canvas;
  const wm = project.watermark;
  const wmUrl = wm ? urls[sourceKey(wm.source)] : undefined;
  const firstClip = project.video?.[0];
  const loading = !!firstClip && !urls[sourceKey(firstClip.source)];

  return (
    <div className="flex h-full min-h-0 w-full flex-col items-center justify-center gap-2">
      <div
        className="relative max-h-full max-w-full overflow-hidden rounded-sm bg-black"
        style={{ aspectRatio: `${width} / ${height}`, height: height >= width ? '100%' : undefined, width: width > height ? '100%' : undefined }}
      >
        {previewRender.src ? (
          <video key={previewRender.src} src={previewRender.src} controls autoPlay className="size-full object-contain" />
        ) : (
          <>
            <video ref={playback.videoRef} className="size-full object-contain" playsInline preload="auto" muted={false} />
            <SubtitleOverlay />
            {wm && wmUrl && <img src={wmUrl} alt="" aria-hidden="true" style={watermarkStyle(wm.position, wm.size ?? 0.15, wm.margin ?? 0.03, wm.opacity ?? 0.8)} />}
            {(project.audio ?? []).map((a) => {
              const url = urls[sourceKey(a.source)];
              return url && a.id ? (
                <audio
                  key={a.id}
                  src={url}
                  preload="auto"
                  ref={(el) => {
                    if (el) playback.audioRefs.current.set(a.id!, el);
                    else playback.audioRefs.current.delete(a.id!);
                  }}
                />
              ) : null;
            })}
            {loading && (
              <div className="absolute inset-0 grid place-items-center text-xs text-white/80">
                <span className="flex items-center gap-2">
                  <Spinner /> Video wird vorbereitet…
                </span>
              </div>
            )}
          </>
        )}
        {!previewRender.src && <PreviewLayers playback={playback} />}
        {safeZone &&
          SAFE_ZONES[safeZone].map((z) => (
            <div
              key={z.label}
              title={z.label}
              className="pointer-events-none absolute border border-dashed border-white/60 bg-danger/35"
              style={{ left: `${z.rect.x * 100}%`, top: `${z.rect.y * 100}%`, width: `${z.rect.w * 100}%`, height: `${z.rect.h * 100}%` }}
            >
              <span className="absolute top-0.5 left-1 text-[9px] leading-tight font-medium text-white drop-shadow">{z.label}</span>
            </div>
          ))}
      </div>
      {previewRender.src && (
        <div className="flex items-center gap-2 text-xs text-muted">
          <Film className="size-3.5" aria-hidden="true" />
          Gerenderte Vorschau – so sieht das fertige Video aus.
          <Button size="sm" variant="ghost" onClick={previewRender.clear}>
            <X />
            Zur Live-Vorschau
          </Button>
        </div>
      )}
      {!previewRender.src && (project.intro || project.outro || project.overlays?.length) ? (
        <p className={cn('text-micro text-muted')}>Intro, Outro und Einblendungen zeigt die gerenderte Vorschau.</p>
      ) : null}
    </div>
  );
}
