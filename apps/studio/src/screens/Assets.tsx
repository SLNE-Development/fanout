import { RelativeTime } from '@fanout/ui/components/time';
import { formatBytes } from '@fanout/ui/format';
import { ToggleChip } from '@fanout/ui/components/chip';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input, Label, Textarea } from '@fanout/ui/components/input';
import { EmptyState, Progress, Segmented } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { cn } from '@fanout/ui/cn';
import { useMutation, useQuery } from '@tanstack/react-query';
import { convertFileSrc } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import {
  ChevronDown,
  ChevronRight,
  Download,
  Ellipsis,
  File,
  Film,
  Folder,
  FolderOpen,
  FolderPlus,
  Image as ImageIcon,
  LayoutGrid,
  List,
  Music,
  Pencil,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import { useEffect, useId, useMemo, useState, type ReactNode } from 'react';
import { ActionMenu } from '@fanout/ui/components/action-menu';
import { Dock, Main, Sidebar } from '../components/Shell';
import { TagInput } from '../components/TagInput';
import { KeyValue, NavRow, PanelHeader, Refreshing, SearchField } from '../components/ui';
import { ASSET_KIND_LABEL, VIDEO_EXTENSIONS } from '../lib/constants';
import { useConfirm } from '@fanout/ui/components/confirm';
import { useFileDrop } from '../lib/fileDrop';
import { aspectLabel, formatDuration } from '../lib/format';
import { files, hub, type Asset, type AssetFolder, type AssetKind } from '../lib/hub';
import { cachedBlobUrl, fileExt, fileName, localSrc, probeAudio, probeImage, probeVideo } from '../lib/media';
import { can, canAnywhere } from '../lib/permissions';
import { keys, queryClient } from '../lib/query';
import { useSession } from '../lib/session';
import { useToast } from '@fanout/ui/components/toast';
import { useUploads } from '../lib/uploads';
import { useDebounced } from '../lib/useDebounced';
import { useInView } from '../lib/useInView';

type FolderSel = 'all' | 'root' | string;
const KINDS: { value: AssetKind | 'all'; label: string }[] = [
  { value: 'all', label: 'Alle' },
  { value: 'audio', label: 'Musik' },
  { value: 'image', label: 'Bilder' },
  { value: 'video', label: 'Clips' },
  { value: 'font', label: 'Fonts' },
  { value: 'other', label: 'Sonstiges' },
];

const AUDIO = ['mp3', 'wav', 'm4a', 'aac', 'ogg', 'flac'];
const IMAGE = ['jpg', 'jpeg', 'png', 'webp', 'gif', 'svg', 'avif'];

/** Placeholder background per kind: a theme colour mixed into the sunken surface (works in light and dark). */
const mix = (token: string) => `color-mix(in srgb, var(${token}) 14%, var(--surface-sunken))`;
const TINT: Record<AssetKind, string> = {
  audio: mix('--accent'),
  image: mix('--warning'),
  video: mix('--tt'),
  font: 'var(--surface-sunken)',
  other: 'var(--surface-sunken)',
};

/** Writes a changed asset into every cached asset list, so edits show at once (before the Hub answers). */
function patchCachedAsset(id: string, patch: Partial<Asset>) {
  queryClient.setQueriesData<Asset[]>({ queryKey: keys.allAssets }, (list) => list?.map((a) => (a.id === id ? { ...a, ...patch } : a)));
}

function folderPath(folders: AssetFolder[], id: string | null): AssetFolder[] {
  const path: AssetFolder[] = [];
  let current = folders.find((f) => f.id === id);
  while (current && path.length < 32) {
    path.unshift(current);
    current = folders.find((f) => f.id === current!.parent_id);
  }
  return path;
}

function useAssetBlob(asset: Asset, enabled: boolean) {
  return useQuery({
    queryKey: ['asset-blob', asset.id],
    queryFn: () => cachedBlobUrl(hub.assetContentPath(asset.id), asset.content_type),
    enabled,
    staleTime: Infinity,
    retry: false,
  });
}

/** Registers a font asset and returns the CSS family name to render samples with. */
function useAssetFont(asset: Asset, enabled: boolean): string | null {
  const isFont = asset.kind === 'font';
  const blob = useAssetBlob(asset, enabled && isFont);
  const [family, setFamily] = useState<string | null>(null);
  useEffect(() => {
    // The query cache is shared with the image preview of the same asset, so a disabled query still sees its data.
    if (!blob.data || !isFont) return;
    const name = `asset-${asset.id}`;
    const face = new FontFace(name, `url(${blob.data})`);
    face
      .load()
      .then((f) => {
        document.fonts.add(f);
        setFamily(name);
      })
      .catch(() => setFamily(null));
  }, [blob.data, asset.id, isFont]);
  return family;
}

function assetMeta(a: Asset): string {
  const parts: string[] = [];
  if (a.width && a.height) parts.push(`${a.width} × ${a.height}`);
  else if (a.duration_ms) parts.push(formatDuration(a.duration_ms));
  parts.push(formatBytes(a.size));
  return parts.join(' · ');
}

function Preview({ asset, large = false }: { asset: Asset; large?: boolean }) {
  const [ref, seen] = useInView<HTMLDivElement>();
  const image = useAssetBlob(asset, seen && asset.kind === 'image');
  const font = useAssetFont(asset, seen);
  const label =
    asset.kind === 'video'
      ? [formatDuration(asset.duration_ms), asset.width && asset.width >= 3840 ? '4K' : aspectLabel(asset.width, asset.height)].filter((x) => x && x !== '–').join(' · ')
      : asset.kind === 'audio'
        ? formatDuration(asset.duration_ms)
        : null;
  return (
    <div
      ref={ref}
      className={cn('relative grid place-items-center overflow-hidden text-muted', large ? 'h-[180px] rounded-md' : 'h-[118px]')}
      style={{ background: TINT[asset.kind] }}
    >
      {!large && <span className="absolute top-1.5 left-1.5 z-[1] rounded-[3px] bg-black/65 px-1.5 py-px text-[10.5px] font-semibold text-white">{ASSET_KIND_LABEL[asset.kind]}</span>}
      {asset.kind === 'image' ? (
        image.data ? (
          <img src={image.data} alt="" className="absolute inset-0 size-full object-contain" draggable={false} />
        ) : image.isError ? (
          <ImageIcon aria-hidden="true" className="size-5" />
        ) : (
          <Spinner label="Vorschau wird geladen" className="text-muted" />
        )
      ) : asset.kind === 'audio' ? (
        <Music aria-hidden="true" className="size-6 text-primary" />
      ) : asset.kind === 'video' ? (
        <Film aria-hidden="true" className="size-6" />
      ) : asset.kind === 'font' ? (
        <span className="text-[40px] font-semibold text-text" style={font ? { fontFamily: font } : undefined}>
          Aa
        </span>
      ) : (
        <span className="flex flex-col items-center gap-1">
          <File aria-hidden="true" className="size-6" />
          <span className="font-mono text-micro uppercase">{fileExt(asset.name) || 'Datei'}</span>
        </span>
      )}
      {label && label !== '–' && <span className="absolute right-1.5 bottom-1.5 rounded-[3px] bg-black/70 px-1.5 font-mono text-[10.5px] text-white">{label}</span>}
    </div>
  );
}

export function Assets() {
  const { me } = useSession();
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const uploads = useUploads();
  const [folder, setFolder] = useState<FolderSel>('all');
  const [kind, setKind] = useState<AssetKind | 'all'>('all');
  const [query, setQuery] = useState('');
  const q = useDebounced(query.trim(), 250);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [view, setView] = useState<'grid' | 'list'>('grid');
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [folderDialog, setFolderDialog] = useState<{ mode: 'create' | 'rename'; id?: string; parentId: string | null; name: string } | null>(null);
  const folderNameId = useId();

  const canUpload = canAnywhere(me, 'asset.upload');
  const canManage = can(me, 'asset.manage');

  const folders = useQuery({ queryKey: keys.assetFolders, queryFn: hub.assetFolders });
  const params = { folder_id: folder === 'all' ? undefined : folder, kind: kind === 'all' ? undefined : kind, q: q || undefined };
  const assets = useQuery({ queryKey: keys.assets(params), queryFn: () => hub.assets(params) });
  const usage = useQuery({ queryKey: keys.assetUsage, queryFn: hub.assetUsage });

  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: keys.allAssets });
    void queryClient.invalidateQueries({ queryKey: keys.assetFolders });
    void queryClient.invalidateQueries({ queryKey: keys.assetUsage });
  };

  const folderList = folders.data ?? [];
  const children = useMemo(() => {
    const map = new Map<string | null, AssetFolder[]>();
    for (const f of folderList) {
      const list = map.get(f.parent_id) ?? [];
      list.push(f);
      map.set(f.parent_id, list);
    }
    for (const list of map.values()) list.sort((a, b) => a.name.localeCompare(b.name, 'de'));
    return map;
  }, [folderList]);

  const selected = assets.data?.find((a) => a.id === selectedId) ?? null;
  const currentFolder = folder !== 'all' && folder !== 'root' ? folderList.find((f) => f.id === folder) : undefined;
  const title = folder === 'all' ? 'Alle Assets' : folder === 'root' ? 'Ohne Ordner' : (currentFolder?.name ?? 'Ordner');
  const totalSize = (assets.data ?? []).reduce((s, a) => s + a.size, 0);
  const assetUploads = uploads.items.filter((u) => u.kind === 'asset' && (u.status === 'uploading' || u.status === 'queued'));

  // ---- uploads
  const uploadFiles = async (paths: string[]) => {
    if (!canUpload || paths.length === 0) return;
    const folderId = currentFolder?.id;
    const results = await Promise.allSettled(
      paths.map(async (path) => {
        const ext = fileExt(path);
        const query: Record<string, string> = { filename: fileName(path) };
        if (folderId) query.folder_id = folderId;
        try {
          if (VIDEO_EXTENSIONS.includes(ext)) {
            const meta = await probeVideo(await localSrc(path));
            if (meta) Object.assign(query, { duration_ms: String(meta.duration_ms), width: String(meta.width), height: String(meta.height) });
          } else if (AUDIO.includes(ext)) {
            const meta = await probeAudio(await localSrc(path));
            if (meta) query.duration_ms = String(meta.duration_ms);
          } else if (IMAGE.includes(ext)) {
            const meta = await probeImage(await localSrc(path));
            if (meta) Object.assign(query, { width: String(meta.width), height: String(meta.height) });
          }
        } catch {
          // Metadata is optional.
        }
        const asset = await uploads.start<Asset>({ kind: 'asset', path, query, note: currentFolder ? `Ordner: ${currentFolder.name}` : undefined });
        refresh();
        return asset;
      }),
    );
    const failed = results.filter((r): r is PromiseRejectedResult => r.status === 'rejected' && (r.reason as { code?: string })?.code !== 'canceled');
    const done = results.filter((r) => r.status === 'fulfilled').length;
    if (done > 0) toast({ tone: 'success', title: done === 1 ? '1 Asset hochgeladen' : `${done} Assets hochgeladen` });
    if (failed.length > 0) fail(failed.length === 1 ? 'Upload fehlgeschlagen' : `${failed.length} Uploads fehlgeschlagen`, failed[0]!.reason);
  };

  const pickFiles = async () => {
    const picked = await open({ multiple: true, directory: false });
    if (Array.isArray(picked)) void uploadFiles(picked);
    else if (typeof picked === 'string') void uploadFiles([picked]);
  };

  const over = useFileDrop((paths) => void uploadFiles(paths), canUpload);

  // ---- folders
  const saveFolder = useMutation({
    mutationFn: async (d: NonNullable<typeof folderDialog>) =>
      d.mode === 'create' ? hub.createAssetFolder(d.name.trim(), d.parentId) : hub.updateAssetFolder(d.id!, { name: d.name.trim() }),
    onSuccess: (f, d) => {
      refresh();
      setFolderDialog(null);
      if (d.mode === 'create') {
        if (f.parent_id) setExpanded((s) => new Set(s).add(f.parent_id!));
        setFolder(f.id);
      }
    },
    onError: (err) => fail('Ordner konnte nicht gespeichert werden', err),
  });

  const deleteFolder = async (f: AssetFolder) => {
    const ok = await confirm({
      title: `Ordner „${f.name}“ löschen?`,
      description: 'Nur leere Ordner können gelöscht werden.',
      confirmLabel: 'Löschen',
      danger: true,
    });
    if (!ok) return;
    try {
      await hub.deleteAssetFolder(f.id);
      if (folder === f.id) setFolder(f.parent_id ?? 'all');
      refresh();
      toast({ tone: 'success', title: 'Ordner gelöscht' });
    } catch (err) {
      fail('Ordner konnte nicht gelöscht werden', err);
    }
  };

  const renderTree = (parent: string | null, depth: number): ReactNode =>
    (children.get(parent) ?? []).map((f) => {
      const kids = children.get(f.id) ?? [];
      const isOpen = expanded.has(f.id);
      return (
        <li key={f.id} role="treeitem" aria-expanded={kids.length > 0 ? isOpen : undefined} aria-selected={folder === f.id}>
          <div
            className={cn(
              'group flex h-7 items-center gap-1 rounded-sm pr-1 text-sm hover:bg-surface-raised',
              folder === f.id && 'bg-surface-raised shadow-[inset_2px_0_0_var(--accent)]',
            )}
            style={{ paddingLeft: 4 + depth * 16 }}
          >
            {kids.length > 0 ? (
              <button
                type="button"
                aria-label={isOpen ? `${f.name} zuklappen` : `${f.name} aufklappen`}
                onClick={() =>
                  setExpanded((s) => {
                    const n = new Set(s);
                    if (isOpen) n.delete(f.id);
                    else n.add(f.id);
                    return n;
                  })
                }
                className="grid size-5 cursor-pointer place-items-center rounded-sm border-0 bg-transparent p-0 text-muted hover:text-text"
              >
                {isOpen ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
              </button>
            ) : (
              <span className="size-5" />
            )}
            <button type="button" onClick={() => setFolder(f.id)} className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 border-0 bg-transparent p-0 text-left text-text">
              {folder === f.id ? <FolderOpen aria-hidden="true" className="size-4 shrink-0 text-muted" /> : <Folder aria-hidden="true" className="size-4 shrink-0 text-muted" />}
              <span className="truncate">{f.name}</span>
            </button>
            <span className="font-mono text-[11.5px] text-muted">{f.asset_count}</span>
            {(canUpload || canManage) && (
              <ActionMenu
                label={`Aktionen für Ordner ${f.name}`}
                triggerClassName="size-6 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-[popup-open]:opacity-100"
                trigger={<Ellipsis />}
                items={[
                  ...(canUpload ? [{ label: 'Unterordner anlegen', icon: <FolderPlus />, onSelect: () => setFolderDialog({ mode: 'create', parentId: f.id, name: '' }) }] : []),
                  ...(canManage
                    ? [
                        { label: 'Umbenennen', icon: <Pencil />, onSelect: () => setFolderDialog({ mode: 'rename', id: f.id, parentId: f.parent_id, name: f.name }) },
                        { label: 'Löschen', icon: <Trash2 />, danger: true, onSelect: () => void deleteFolder(f) },
                      ]
                    : []),
                ]}
              />
            )}
          </div>
          {kids.length > 0 && isOpen && (
            <ul role="group" className="m-0 list-none p-0">
              {renderTree(f.id, depth + 1)}
            </ul>
          )}
        </li>
      );
    });

  const quota = usage.data?.quota_bytes ?? null;

  return (
    <>
      <Sidebar collapseKey="assets" label="Asset-Ordner">
        <PanelHeader title="Assets" />
        <div className="flex flex-col gap-3.5 px-2.5 pb-2">
          <SearchField value={query} onChange={setQuery} placeholder="Name oder Tag…" label="Assets suchen" />
          <div className="flex flex-wrap gap-[5px]" role="group" aria-label="Art filtern">
            {KINDS.map((k) => (
              <ToggleChip key={k.value} pressed={kind === k.value} onClick={() => setKind(k.value)}>
                {k.label}
              </ToggleChip>
            ))}
          </div>
        </div>
        <nav aria-label="Ordner" className="flex flex-col gap-px px-1.5 py-1">
          <NavRow active={folder === 'all'} onClick={() => setFolder('all')}>
            <LayoutGrid aria-hidden="true" />
            Alle Assets
          </NavRow>
          <NavRow active={folder === 'root'} onClick={() => setFolder('root')}>
            <Folder aria-hidden="true" />
            Ohne Ordner
          </NavRow>
          {folders.isPending && <p className="px-2 py-1 text-xs text-muted">Ordner laden…</p>}
          {folders.isError && <p className="px-2 py-1 text-xs text-danger">Ordner konnten nicht geladen werden.</p>}
          <ul role="tree" aria-label="Ordnerbaum" className="m-0 list-none p-0">
            {renderTree(null, 0)}
          </ul>
        </nav>
        <div className="flex-1" />
        <div className="flex flex-col gap-1.5 border-t border-line p-3">
          <div className="flex items-center text-xs">
            <span>Speicher für Assets</span>
            <span className="ml-auto font-mono text-muted">
              {usage.data ? `${formatBytes(usage.data.bytes)}${quota ? ` / ${formatBytes(quota)}` : ''}` : '…'}
            </span>
          </div>
          {quota ? <Progress value={((usage.data?.bytes ?? 0) / quota) * 100} label="Speicherbelegung" /> : null}
          <span className="text-micro text-muted">{quota ? 'Speicherlimit im Hub festgelegt' : 'Kein Speicherlimit festgelegt'}</span>
        </div>
      </Sidebar>

      <Main label="Assets" className="relative flex flex-col gap-3.5">
        <nav aria-label="Pfad" className="flex items-center gap-1.5 text-xs text-muted">
          <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-muted hover:text-text" onClick={() => setFolder('all')}>
            Assets
          </button>
          {currentFolder &&
            folderPath(folderList, currentFolder.id).map((f) => (
              <span key={f.id} className="flex items-center gap-1.5">
                <span aria-hidden="true">/</span>
                <button
                  type="button"
                  className={cn('cursor-pointer border-0 bg-transparent p-0 hover:text-text', f.id === currentFolder.id ? 'text-text' : 'text-muted')}
                  onClick={() => setFolder(f.id)}
                >
                  {f.name}
                </button>
              </span>
            ))}
          {folder === 'root' && (
            <>
              <span aria-hidden="true">/</span>
              <span className="text-text">Ohne Ordner</span>
            </>
          )}
        </nav>
        <div className="flex items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <h1 className="truncate text-xl font-semibold">{title}</h1>
            {assets.data && (
              <span className="text-muted">
                {assets.data.length === 1 ? '1 Asset' : `${assets.data.length} Assets`} · {formatBytes(totalSize)}
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            <Segmented
              name="asset-view"
              label="Ansicht"
              value={view}
              onChange={setView}
              options={[
                { value: 'grid', label: <LayoutGrid aria-label="Rasteransicht" className="size-3.5" /> },
                { value: 'list', label: <List aria-label="Listenansicht" className="size-3.5" /> },
              ]}
            />
            {canUpload && (
              <>
                <Button onClick={() => setFolderDialog({ mode: 'create', parentId: currentFolder?.id ?? null, name: '' })}>
                  <FolderPlus />
                  Neuer Ordner
                </Button>
                <Button variant="primary" onClick={() => void pickFiles()}>
                  <Upload />
                  Hochladen
                </Button>
              </>
            )}
          </div>
        </div>

        {assetUploads.length > 0 && (
          <div className="flex flex-col gap-1.5 rounded-md border border-line bg-surface px-3.5 py-2.5" aria-label="Laufende Uploads">
            <div className="grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-x-4 gap-y-1.5">
              {assetUploads.slice(0, 6).map((u) => (
                <div key={u.id} className="flex flex-col gap-1">
                  <div className="flex items-center gap-1.5 text-micro">
                    <span className="min-w-0 truncate font-mono">{u.name}</span>
                    <span className="ml-auto font-mono text-muted">{u.status === 'queued' ? 'wartet' : `${u.total ? Math.floor((u.sent / u.total) * 100) : 0} %`}</span>
                    <button type="button" aria-label={`Upload ${u.name} abbrechen`} onClick={() => uploads.cancel(u.id)} className="grid size-4 cursor-pointer place-items-center border-0 bg-transparent p-0 text-muted hover:text-text">
                      <X className="size-3" />
                    </button>
                  </div>
                  <Progress value={u.total ? (u.sent / u.total) * 100 : 0} label={`Upload ${u.name}`} />
                </div>
              ))}
            </div>
            {assetUploads.length > 6 && <span className="text-micro text-muted">+ {assetUploads.length - 6} weitere</span>}
          </div>
        )}

        {assets.isPending ? (
          <LoadingState label="Assets werden geladen…" />
        ) : assets.isError && !assets.data ? (
          <ErrorState error={assets.error} onRetry={() => void assets.refetch()} title="Assets konnten nicht geladen werden" />
        ) : assets.data.length === 0 ? (
          <EmptyState
            icon={q || kind !== 'all' ? <FolderOpen /> : <Upload />}
            title={q || kind !== 'all' ? 'Keine Treffer' : 'Hier ist noch nichts'}
            description={
              q || kind !== 'all'
                ? 'Filter oder Suche anpassen.'
                : canUpload
                  ? `Dateien ins Fenster ziehen oder „Hochladen“ nutzen – sie landen ${currentFolder ? `in „${currentFolder.name}“` : 'ohne Ordner'}. Musik, Bilder, Clips, Grafiken und Fonts.`
                  : undefined
            }
          />
        ) : view === 'grid' ? (
          <Refreshing active={assets.isPlaceholderData} className="grid grid-cols-[repeat(auto-fill,minmax(190px,1fr))] gap-3">
            {assets.data.map((a) => (
              <button
                key={a.id}
                type="button"
                onClick={() => setSelectedId(a.id)}
                aria-pressed={selectedId === a.id}
                className={cn(
                  'flex cursor-pointer flex-col overflow-hidden rounded-md border border-line bg-surface p-0 text-left text-text hover:border-line-strong',
                  selectedId === a.id && 'border-primary hover:border-primary',
                )}
              >
                <Preview asset={a} />
                <span className="flex min-w-0 flex-col gap-[3px] px-[11px] pt-[9px] pb-[11px]">
                  <span className="truncate font-mono text-xs">{a.name}</span>
                  <span className="truncate text-micro text-muted">{a.license_note ? `${a.license_note} · ${formatBytes(a.size)}` : assetMeta(a)}</span>
                </span>
              </button>
            ))}
          </Refreshing>
        ) : (
          <Refreshing active={assets.isPlaceholderData} className="overflow-hidden rounded-md border border-line bg-surface">
            <Table>
              <thead>
                <tr>
                  <Th>Name</Th>
                  <Th>Art</Th>
                  <Th>Details</Th>
                  <Th>Tags</Th>
                  <Th className="text-right">Hochgeladen</Th>
                </tr>
              </thead>
              <tbody>
                {assets.data.map((a) => (
                  <tr key={a.id} onClick={() => setSelectedId(a.id)} className={cn('cursor-pointer hover:bg-surface-raised', selectedId === a.id && 'bg-accent-soft hover:bg-accent-soft')}>
                    <Td className="max-w-0 w-2/5">
                      <button type="button" onClick={() => setSelectedId(a.id)} className="block max-w-full cursor-pointer truncate border-0 bg-transparent p-0 text-left font-mono text-xs text-text hover:text-primary">
                        {a.name}
                      </button>
                    </Td>
                    <Td>{ASSET_KIND_LABEL[a.kind]}</Td>
                    <Td className="font-mono text-xs text-muted">{assetMeta(a)}</Td>
                    <Td className="text-xs text-muted">{a.tags.join(', ') || '–'}</Td>
                    <Td className="text-right text-xs text-muted">
                      <RelativeTime value={a.created_at} />
                    </Td>
                  </tr>
                ))}
              </tbody>
            </Table>
          </Refreshing>
        )}
        {over && canUpload && (
          <div className="pointer-events-none absolute inset-3 grid place-items-center rounded-lg border-2 border-dashed border-primary bg-accent-soft">
            <span className="rounded-md bg-surface px-4 py-2 font-semibold shadow-overlay">
              Loslassen zum Hochladen {currentFolder ? `in „${currentFolder.name}“` : '(ohne Ordner)'}
            </span>
          </div>
        )}
      </Main>

      {/* The details column is always there, so selecting an asset never reflows the grid. */}
      {selected ? (
        <AssetDetails key={selected.id} asset={selected} folders={folderList} onClose={() => setSelectedId(null)} onChanged={refresh} />
      ) : (
        <Dock label="Asset-Details">
          <div className="flex flex-1 flex-col items-center justify-center gap-2 px-6 text-center text-xs text-muted">
            <File aria-hidden="true" className="size-6" />
            Wähle ein Asset, um Vorschau, Ordner, Lizenz und Tags zu sehen.
          </div>
        </Dock>
      )}

      <Dialog
        open={folderDialog !== null}
        onOpenChange={(o) => !o && setFolderDialog(null)}
        title={folderDialog?.mode === 'rename' ? 'Ordner umbenennen' : 'Neuer Ordner'}
        description={
          folderDialog?.mode === 'create' && folderDialog.parentId
            ? `in „${folderList.find((f) => f.id === folderDialog.parentId)?.name ?? ''}“`
            : undefined
        }
        footer={
          <>
            <Button onClick={() => setFolderDialog(null)}>Abbrechen</Button>
            <Button variant="primary" disabled={!folderDialog?.name.trim() || saveFolder.isPending} onClick={() => folderDialog && saveFolder.mutate(folderDialog)}>
              {saveFolder.isPending && <Spinner />}
              {folderDialog?.mode === 'rename' ? 'Umbenennen' : 'Anlegen'}
            </Button>
          </>
        }
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (folderDialog?.name.trim()) saveFolder.mutate(folderDialog);
          }}
        >
          <Field label="Name" htmlFor={folderNameId}>
            <Input id={folderNameId} autoFocus value={folderDialog?.name ?? ''} onChange={(e) => setFolderDialog((d) => d && { ...d, name: e.target.value })} />
          </Field>
        </form>
      </Dialog>
    </>
  );
}

function AssetDetails({ asset, folders, onClose, onChanged }: { asset: Asset; folders: AssetFolder[]; onClose: () => void; onChanged: () => void }) {
  const { me } = useSession();
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const [name, setName] = useState(asset.name);
  const [license, setLicense] = useState(asset.license_note);
  const [downloading, setDownloading] = useState(false);
  const ids = { name: useId(), folder: useId(), license: useId(), tags: useId() };
  const editable = asset.uploaded_by.id === me.id || can(me, 'asset.manage');
  const blob = useAssetBlob(asset, asset.kind === 'image' || asset.kind === 'audio');
  const font = useAssetFont(asset, true);
  const [videoSrc, setVideoSrc] = useState<string | null>(null);
  const [videoState, setVideoState] = useState<'idle' | 'loading' | 'error'>('idle');

  // Optimistic: the change shows immediately in the dock and the grid; a failure rolls back via a refetch.
  const update = useMutation({
    mutationFn: (input: Parameters<typeof hub.updateAsset>[1]) => hub.updateAsset(asset.id, input),
    onMutate: (input) => patchCachedAsset(asset.id, input),
    onSuccess: (saved) => {
      patchCachedAsset(saved.id, saved);
      onChanged();
    },
    onError: (err) => {
      onChanged();
      setName(asset.name);
      setLicense(asset.license_note);
      fail('Änderung nicht gespeichert', err);
    },
  });

  const loadVideo = async () => {
    setVideoState('loading');
    try {
      const path = await files.cacheMedia(hub.assetContentPath(asset.id), `asset-${asset.id}.${fileExt(asset.name) || 'mp4'}`);
      setVideoSrc(convertFileSrc(path));
      setVideoState('idle');
    } catch (err) {
      setVideoState('error');
      fail('Video konnte nicht geladen werden', err);
    }
  };

  const download = async () => {
    const target = await save({ defaultPath: asset.name });
    if (!target) return;
    setDownloading(true);
    try {
      await files.saveDownload(hub.assetContentPath(asset.id), target);
      toast({ tone: 'success', title: 'Gespeichert', description: target });
    } catch (err) {
      fail('Download fehlgeschlagen', err);
    } finally {
      setDownloading(false);
    }
  };

  const remove = async () => {
    const ok = await confirm({ title: `„${asset.name}“ löschen?`, description: 'Das Asset wird im Hub gelöscht.', confirmLabel: 'Löschen', danger: true });
    if (!ok) return;
    try {
      await hub.deleteAsset(asset.id);
      onChanged();
      onClose();
      toast({ tone: 'success', title: 'Asset gelöscht' });
    } catch (err) {
      fail('Löschen fehlgeschlagen', err);
    }
  };

  const folderName = folders.find((f) => f.id === asset.folder_id)?.name ?? 'Ohne Ordner';

  return (
    <Dock label="Asset-Details">
      <div className="flex items-center justify-between border-b border-line px-3 pt-3 pb-2">
        <h2 className="text-title font-semibold">Details</h2>
        <Button variant="ghost" size="icon" aria-label="Details schließen" onClick={onClose}>
          <X />
        </Button>
      </div>
      <div className="flex flex-col gap-3.5 p-3.5">
        {asset.kind === 'image' && blob.data ? (
          <img src={blob.data} alt={asset.name} className="max-h-[220px] w-full rounded-md border border-line object-contain" />
        ) : asset.kind === 'audio' ? (
          <div className="flex flex-col gap-2.5 rounded-md border border-line p-3.5" style={{ background: TINT.audio }}>
            <Music aria-hidden="true" className="size-6 text-primary" />
            {blob.data ? <audio controls src={blob.data} className="w-full" aria-label={`${asset.name} abspielen`} /> : blob.isError ? <span className="text-xs text-danger">Konnte nicht geladen werden.</span> : <Spinner label="Wird geladen…" className="text-muted" />}
          </div>
        ) : asset.kind === 'video' ? (
          videoSrc ? (
            <video controls src={videoSrc} className="max-h-[240px] w-full rounded-md bg-black" aria-label={`${asset.name} abspielen`} />
          ) : (
            <div className="grid h-[150px] place-items-center rounded-md" style={{ background: TINT.video }}>
              <Button onClick={() => void loadVideo()} disabled={videoState === 'loading'}>
                {videoState === 'loading' ? <Spinner /> : <Film />}
                Vorschau laden ({formatBytes(asset.size)})
              </Button>
            </div>
          )
        ) : asset.kind === 'font' ? (
          <div className="flex flex-col gap-1 rounded-md border border-line bg-surface-sunken p-3.5" style={font ? { fontFamily: font } : undefined}>
            <span className="text-[40px] leading-none font-semibold">Aa</span>
            <span className="text-title">Zwölf Boxkämpfer jagen Viktor quer über den großen Sylter Deich.</span>
          </div>
        ) : (
          <Preview asset={asset} large />
        )}

        <div className="flex flex-col gap-1.5">
          <Label htmlFor={ids.name}>Name</Label>
          <Input
            id={ids.name}
            className="font-mono"
            value={name}
            readOnly={!editable}
            onChange={(e) => setName(e.target.value)}
            onBlur={() => {
              // An empty name is not allowed – go back to the saved one.
              if (!name.trim()) setName(asset.name);
              else if (name.trim() !== asset.name) update.mutate({ name: name.trim() });
            }}
            onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
          />
          <span className="text-micro text-muted">
            hochgeladen von {asset.uploaded_by.name} · <RelativeTime value={asset.created_at} />
          </span>
        </div>

        <KeyValue
          labelWidth={96}
          items={[
            ['Typ', <span title={asset.content_type}>{`${ASSET_KIND_LABEL[asset.kind]}${fileExt(asset.name) ? ` · ${fileExt(asset.name).toUpperCase()}` : ''}`}</span>],
            ...(asset.duration_ms ? ([['Dauer', <span className="font-mono">{formatDuration(asset.duration_ms)}</span>]] as [ReactNode, ReactNode][]) : []),
            ...(asset.width && asset.height ? ([['Auflösung', <span className="font-mono">{`${asset.width} × ${asset.height}`}</span>]] as [ReactNode, ReactNode][]) : []),
            ['Größe', <span className="font-mono">{formatBytes(asset.size)}</span>],
            ['Ordner', folderName],
          ]}
        />

        {editable && (
          <Field label="Ordner" htmlFor={ids.folder}>
            <Select
              id={ids.folder}
              value={asset.folder_id ?? ''}
              onChange={(v) => update.mutate({ folder_id: v || null })}
              options={[
                { value: '', label: 'Ohne Ordner' },
                ...folders
                  .map((f) => ({ value: f.id, label: folderPath(folders, f.id).map((x) => x.name).join(' / ') }))
                  .sort((a, b) => a.label.localeCompare(b.label, 'de')),
              ]}
            />
          </Field>
        )}

        <Field label="Lizenz" htmlFor={ids.license} help="z. B. Quelle, Lizenznummer, erlaubte Plattformen, Ablaufdatum">
          <Textarea
            id={ids.license}
            rows={3}
            className="min-h-16"
            value={license}
            readOnly={!editable}
            onChange={(e) => setLicense(e.target.value)}
            onBlur={() => license !== asset.license_note && update.mutate({ license_note: license })}
          />
        </Field>

        <div className="flex flex-col gap-1.5">
          <Label htmlFor={ids.tags}>Tags</Label>
          <TagInput id={ids.tags} value={asset.tags} disabled={!editable} onChange={(tags) => update.mutate({ tags })} placeholder="Tag hinzufügen…" />
        </div>

        <div className="flex items-center gap-2 border-t border-line pt-2.5 text-xs">
          <span>Verwendet in</span>
          <span className="ml-auto text-muted">{asset.used_in.length === 0 ? 'noch nirgends' : asset.used_in.map((u) => u.title).join(', ')}</span>
        </div>

        {asset.kind === 'audio' && (
          <Notice>Musik wird vor dem Upload ins Video geschnitten. Sounds aus der TikTok- oder Instagram-Bibliothek lassen sich beim Veröffentlichen nicht anhängen.</Notice>
        )}

        <div className="flex items-center gap-2">
          <Button onClick={() => void download()} disabled={downloading}>
            {downloading ? <Spinner /> : <Download />}
            Herunterladen
          </Button>
          {update.isPending && <Badge tone="muted">speichert…</Badge>}
          {editable && (
            <Button variant="danger" className="ml-auto" onClick={() => void remove()}>
              <Trash2 />
              Löschen
            </Button>
          )}
        </div>
      </div>
    </Dock>
  );
}
