/**
 * Picks a file for the editor: from the team's asset library (downloaded into the cache when used) or from
 * this computer (remembered as a picked file, so the project may use it).
 */
import { formatBytes } from '@fanout/ui/format';
import { Button } from '@fanout/ui/components/button';
import { Dialog } from '@fanout/ui/components/dialog';
import { ErrorState, LoadingState } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { open } from '@tauri-apps/plugin-dialog';
import { FolderOpen, Music, Image as ImageIcon, Film } from 'lucide-react';
import { useState } from 'react';
import { SearchField } from '../../../components/ui';
import { media as engineMedia, settings as engineSettings, type Trust } from '../../../lib/engine';
import { formatDuration } from '../../../lib/format';
import { hub, type AssetKind } from '../../../lib/hub';
import { fileName } from '../../../lib/media';
import type { MediaSource } from '../../../lib/project';
import { rememberAssets, rememberName } from './resolve';

export type PickedFile = { source: MediaSource; name: string; duration_ms: number | null; width: number | null; height: number | null };

const EXTENSIONS: Record<'audio' | 'image' | 'video', string[]> = {
  audio: ['mp3', 'wav', 'm4a', 'aac', 'ogg', 'flac'],
  image: ['png', 'jpg', 'jpeg', 'webp'],
  video: ['mp4', 'mov', 'm4v', 'webm'],
};

const KIND_LABEL: Record<'audio' | 'image' | 'video', string> = { audio: 'Musik oder Ton', image: 'Bild', video: 'Video' };

export function AssetPicker({
  open: isOpen,
  onOpenChange,
  kind,
  title,
  trust,
  onPick,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  kind: 'audio' | 'image' | 'video';
  title: string;
  trust: Trust;
  onPick: (file: PickedFile) => void;
}) {
  const { fail } = useToast();
  const [q, setQ] = useState('');
  const assets = useQuery({ queryKey: ['assets', 'picker', kind], queryFn: () => hub.assets({ kind: kind as AssetKind }), enabled: isOpen });
  const list = (assets.data ?? []).filter((a) => !q.trim() || a.name.toLowerCase().includes(q.trim().toLowerCase()) || a.tags.some((t) => t.toLowerCase().includes(q.trim().toLowerCase())));
  const Icon = kind === 'audio' ? Music : kind === 'image' ? ImageIcon : Film;

  const pickLocal = async () => {
    const path = await open({ multiple: false, directory: false, filters: [{ name: KIND_LABEL[kind], extensions: EXTENSIONS[kind] }] });
    if (typeof path !== 'string') return;
    try {
      await engineSettings.allowFile(path);
      const info = await engineMedia.probe(path, trust).catch(() => null);
      onPick({
        source: { kind: 'path', path },
        name: fileName(path),
        duration_ms: info && !info.is_image ? info.duration_ms : null,
        width: info?.video?.display_width ?? null,
        height: info?.video?.display_height ?? null,
      });
      onOpenChange(false);
    } catch (err) {
      fail('Datei kann nicht verwendet werden', err);
    }
  };

  return (
    <Dialog
      open={isOpen}
      onOpenChange={onOpenChange}
      title={title}
      description="Aus der Asset-Bibliothek des Teams oder vom eigenen Computer."
      className="w-[560px]"
      footer={
        <>
          <Button onClick={() => void pickLocal()}>
            <FolderOpen />
            Vom Computer…
          </Button>
          <Button onClick={() => onOpenChange(false)}>Abbrechen</Button>
        </>
      }
    >
      <div className="flex flex-col gap-2">
        <SearchField value={q} onChange={setQ} placeholder="In der Bibliothek suchen…" label="Bibliothek durchsuchen" />
        <div className="max-h-[320px] overflow-y-auto rounded-sm border border-line">
          {assets.isPending ? (
            <LoadingState />
          ) : assets.isError ? (
            <ErrorState error={assets.error} onRetry={() => void assets.refetch()} />
          ) : list.length === 0 ? (
            <p className="p-4 text-center text-xs text-muted">Keine passenden Dateien in der Bibliothek.</p>
          ) : (
            list.map((a) => (
              <button
                key={a.id}
                type="button"
                className="flex w-full cursor-pointer items-center gap-2.5 border-0 border-b border-line bg-transparent px-3 py-2 text-left last:border-b-0 hover:bg-surface-raised"
                onClick={() => {
                  rememberAssets([a]);
                  rememberName({ kind: 'asset', id: a.id }, a.name);
                  onPick({ source: { kind: 'asset', id: a.id }, name: a.name, duration_ms: a.duration_ms, width: a.width, height: a.height });
                  onOpenChange(false);
                }}
              >
                <Icon className="size-4 shrink-0 text-muted" aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate text-sm">{a.name}</span>
                <span className="shrink-0 font-mono text-micro text-muted">
                  {[a.duration_ms ? formatDuration(a.duration_ms) : null, formatBytes(a.size)].filter(Boolean).join(' · ')}
                </span>
              </button>
            ))
          )}
        </div>
      </div>
    </Dialog>
  );
}
