/**
 * Layers over the live preview (crop frame, zoom preview, subtitle preview …). Feature packages register a
 * component once at module load, like panels (see panels.ts); the preview renders every layer inside the
 * canvas-sized box, above the video:
 *
 * ```tsx
 * registerPreviewLayer({ id: 'framing', order: 10, component: FramingLayer });
 * function FramingLayer({ playback }: PreviewLayerProps) { const { project, clock } = useEditor(); … }
 * ```
 *
 * Layers get the playback (its `videoRef` is the live `<video>` element) and everything else via `useEditor()`.
 * They are not shown while a rendered preview plays.
 */
import { createElement, Fragment, useSyncExternalStore, type ComponentType } from 'react';
import type { Playback } from './playback';

export type PreviewLayerProps = { playback: Playback };
export type PreviewLayer = { id: string; order?: number; component: ComponentType<PreviewLayerProps> };

const layers = new Map<string, PreviewLayer>();
const listeners = new Set<() => void>();
let snapshot: PreviewLayer[] = [];

export function registerPreviewLayer(layer: PreviewLayer): () => void {
  layers.set(layer.id, layer);
  snapshot = [...layers.values()].sort((a, b) => (a.order ?? 100) - (b.order ?? 100));
  listeners.forEach((l) => l());
  return () => {
    if (layers.get(layer.id) !== layer) return;
    layers.delete(layer.id);
    snapshot = snapshot.filter((l) => l !== layer);
    listeners.forEach((l) => l());
  };
}

export function PreviewLayers({ playback }: PreviewLayerProps) {
  const list = useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => snapshot,
  );
  return createElement(
    Fragment,
    null,
    list.map((l) => createElement(l.component, { key: l.id, playback })),
  );
}
