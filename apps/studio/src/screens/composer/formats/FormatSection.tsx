/**
 * "Format" card of the composer: video, image post / carousel or YouTube community post. For pictures it holds the
 * ordered list of images and clips (from this computer or the asset library), with drag-to-reorder, the cover
 * photo for TikTok, alt texts for Instagram and the poll of a community post.
 */
import { formatBytes } from '@fanout/ui/format';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Dialog } from '@fanout/ui/components/dialog';
import { Input } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { open } from '@tauri-apps/plugin-dialog';
import { Film, FolderOpen, GripVertical, Image as ImageIcon, Library, Plus, Star, Trash2, X } from 'lucide-react';
import { useState } from 'react';
import { SearchField } from '../../../components/ui';
import { IMAGE_EXTENSIONS, VIDEO_EXTENSIONS } from '../../../lib/constants';
import { formatDuration } from '../../../lib/format';
import { files, hub, type Asset, type Media, type MediaItem, type PostKind, type TikTokOptions, type YouTubeOptions } from '../../../lib/hub';
import { cachedBlobUrl, fileExt, fileName, localSrc, probeImage } from '../../../lib/media';
import { useMediaUpload } from '../../../lib/newPost';
import { useUploads } from '../../../lib/uploads';
import { enabledTargets, type Draft, type TargetDraft } from '../draft';
import { adaptOptions, COMMUNITY_MAX_IMAGES, isImage, KIND_LABEL, MAX_ITEMS, POLL_MAX, POLL_OPTION_MAX } from './rules';

type Update = (fn: (d: Draft) => Draft) => void;

function ItemThumb({ item }: { item: MediaItem }) {
  const image = useQuery({
    queryKey: ['media-blob', item.id],
    queryFn: () => cachedBlobUrl(hub.mediaContentPath(item.id)),
    enabled: isImage(item),
    staleTime: Infinity,
    retry: false,
  });
  return (
    <div className="relative grid size-full place-items-center overflow-hidden bg-surface-sunken text-muted">
      {isImage(item) ? image.data ? <img src={image.data} alt={item.alt_text || item.filename} className="size-full object-cover" /> : <ImageIcon className="size-5" /> : <Film className="size-5" />}
      {!isImage(item) && item.duration_ms !== null && (
        <span className="absolute right-1 bottom-1 rounded-[3px] bg-black/70 px-1 font-mono text-[10px] text-white">{formatDuration(item.duration_ms)}</span>
      )}
    </div>
  );
}

/** Picks images/clips from the team's asset library; they are copied into the post's media. */
function AssetDialog({ open: isOpen, onOpenChange, imagesOnly, onPick }: { open: boolean; onOpenChange: (o: boolean) => void; imagesOnly: boolean; onPick: (a: Asset) => void }) {
  const [q, setQ] = useState('');
  const images = useQuery({ queryKey: ['assets', 'format-picker', 'image'], queryFn: () => hub.assets({ kind: 'image' }), enabled: isOpen });
  const clips = useQuery({ queryKey: ['assets', 'format-picker', 'video'], queryFn: () => hub.assets({ kind: 'video' }), enabled: isOpen && !imagesOnly });
  const all = [...(images.data ?? []), ...(imagesOnly ? [] : (clips.data ?? []))];
  const needle = q.trim().toLowerCase();
  const list = all.filter((a) => !needle || a.name.toLowerCase().includes(needle) || a.tags.some((t) => t.toLowerCase().includes(needle)));
  return (
    <Dialog open={isOpen} onOpenChange={onOpenChange} title={imagesOnly ? 'Bild aus der Bibliothek' : 'Bild oder Clip aus der Bibliothek'} className="w-[560px]" footer={<Button onClick={() => onOpenChange(false)}>Schließen</Button>}>
      <div className="flex flex-col gap-2">
        <SearchField value={q} onChange={setQ} placeholder="In der Bibliothek suchen…" label="Bibliothek durchsuchen" />
        <div className="max-h-[320px] overflow-y-auto rounded-sm border border-line">
          {images.isPending ? (
            <LoadingState />
          ) : images.isError ? (
            <ErrorState error={images.error} onRetry={() => void images.refetch()} />
          ) : list.length === 0 ? (
            <p className="p-4 text-center text-xs text-muted">Keine passenden Dateien in der Bibliothek.</p>
          ) : (
            list.map((a) => (
              <button
                key={a.id}
                type="button"
                className="flex w-full cursor-pointer items-center gap-2.5 border-0 border-b border-line bg-transparent px-3 py-2 text-left last:border-b-0 hover:bg-surface-raised"
                onClick={() => onPick(a)}
              >
                {a.kind === 'image' ? <ImageIcon className="size-4 shrink-0 text-muted" aria-hidden="true" /> : <Film className="size-4 shrink-0 text-muted" aria-hidden="true" />}
                <span className="min-w-0 flex-1 truncate text-sm">{a.name}</span>
                <span className="shrink-0 font-mono text-micro text-muted">
                  {[a.width && a.height ? `${a.width} × ${a.height}` : null, formatBytes(a.size)].filter(Boolean).join(' · ')}
                </span>
              </button>
            ))
          )}
        </div>
      </div>
    </Dialog>
  );
}

function useAddItems(update: Update) {
  const uploads = useUploads();
  const uploadVideo = useMediaUpload();
  const { fail } = useToast();
  const [busy, setBusy] = useState(0);

  const append = (m: Media) => update((d) => ({ ...d, mediaItems: [...d.mediaItems, { ...m, alt_text: '' }] }));

  const uploadPath = async (path: string, name?: string) => {
    const ext = fileExt(path);
    if (VIDEO_EXTENSIONS.includes(ext)) return uploadVideo(path, { note: 'Für das Karussell' });
    const meta = await localSrc(path).then(probeImage).catch(() => null);
    const query: Record<string, string> = { filename: name ?? fileName(path) };
    if (meta) {
      query.width = String(meta.width);
      query.height = String(meta.height);
    }
    return uploads.start<Media>({ kind: 'media', path, query, note: 'Bild für den Post' });
  };

  const run = async (fn: () => Promise<void>) => {
    setBusy((b) => b + 1);
    try {
      await fn();
    } catch (err) {
      fail('Datei konnte nicht hinzugefügt werden', err);
    } finally {
      setBusy((b) => b - 1);
    }
  };

  const fromComputer = (imagesOnly: boolean) =>
    run(async () => {
      const picked = await open({
        multiple: true,
        directory: false,
        filters: [{ name: imagesOnly ? 'Bilder' : 'Bilder und Clips', extensions: imagesOnly ? IMAGE_EXTENSIONS : [...IMAGE_EXTENSIONS, ...VIDEO_EXTENSIONS] }],
      });
      const paths = Array.isArray(picked) ? picked : typeof picked === 'string' ? [picked] : [];
      for (const path of paths) append(await uploadPath(path));
    });

  const fromAsset = (asset: Asset) =>
    run(async () => {
      const ext = fileExt(asset.name) || (asset.content_type.split('/')[1] ?? 'bin').replace('jpeg', 'jpg');
      const local = await files.cacheMedia(hub.assetContentPath(asset.id), `asset-${asset.id}.${ext}`);
      append(await uploadPath(local, asset.name));
    });

  return { busy: busy > 0, fromComputer, fromAsset };
}

function MediaItemsEditor({ draft, update, readOnly, imagesOnly }: { draft: Draft; update: Update; readOnly: boolean; imagesOnly: boolean }) {
  const items = draft.mediaItems;
  const add = useAddItems(update);
  const [assetsOpen, setAssetsOpen] = useState(false);
  const [dragIndex, setDragIndex] = useState<number | null>(null);
  const [overIndex, setOverIndex] = useState<number | null>(null);
  const tiktok = enabledTargets(draft).filter((t) => t.channel.platform === 'tiktok');
  const instagram = enabledTargets(draft).some((t) => t.channel.platform === 'instagram');
  const coverIndex = tiktok.length > 0 ? ((tiktok[0]!.options as TikTokOptions).photo_cover_index ?? 0) : null;
  const max = imagesOnly ? COMMUNITY_MAX_IMAGES : MAX_ITEMS;

  const move = (from: number, to: number) =>
    update((d) => {
      if (from === to) return d;
      const next = [...d.mediaItems];
      const [it] = next.splice(from, 1);
      next.splice(to, 0, it!);
      // Keep the TikTok cover on the same picture.
      const targets = Object.fromEntries(
        Object.entries(d.targets).map(([id, t]) => {
          if (t.channel.platform !== 'tiktok') return [id, t];
          const o = t.options as TikTokOptions;
          const cover = d.mediaItems[o.photo_cover_index ?? 0];
          const idx = cover ? next.indexOf(cover) : 0;
          return [id, { ...t, options: { ...o, photo_cover_index: Math.max(0, idx) } }];
        }),
      );
      return { ...d, mediaItems: next, targets };
    });

  const remove = (index: number) => update((d) => ({ ...d, mediaItems: d.mediaItems.filter((_, i) => i !== index) }));
  const setAlt = (index: number, alt: string) => update((d) => ({ ...d, mediaItems: d.mediaItems.map((m, i) => (i === index ? { ...m, alt_text: alt.slice(0, 1000) } : m)) }));
  const setCover = (index: number) =>
    update((d) => ({
      ...d,
      targets: Object.fromEntries(
        Object.entries(d.targets).map(([id, t]) => [id, t.channel.platform === 'tiktok' ? { ...t, options: { ...(t.options as TikTokOptions), photo_cover_index: index } } : t]),
      ),
    }));

  return (
    <div className="flex flex-col gap-2.5">
      {items.length === 0 ? (
        <p className="rounded-sm border border-dashed border-line-strong px-3 py-6 text-center text-xs text-muted">
          {imagesOnly ? 'Noch keine Bilder – optional bis zu 10 Bilder anhängen.' : 'Noch keine Bilder oder Clips. Ein Bild ergibt einen Bildbeitrag, mehrere ein Karussell.'}
        </p>
      ) : (
        <ol className="m-0 flex list-none flex-col gap-1.5 p-0" aria-label="Bilder und Clips in Reihenfolge">
          {items.map((m, i) => (
            <li
              key={`${m.id}-${i}`}
              draggable={!readOnly}
              onDragStart={(e) => {
                setDragIndex(i);
                e.dataTransfer.effectAllowed = 'move';
              }}
              onDragOver={(e) => {
                if (dragIndex === null) return;
                e.preventDefault();
                setOverIndex(i);
              }}
              onDrop={(e) => {
                e.preventDefault();
                if (dragIndex !== null) move(dragIndex, i);
                setDragIndex(null);
                setOverIndex(null);
              }}
              onDragEnd={() => {
                setDragIndex(null);
                setOverIndex(null);
              }}
              className={cn(
                'flex items-center gap-2.5 rounded-sm border border-line bg-surface p-1.5',
                dragIndex === i && 'opacity-50',
                overIndex === i && dragIndex !== i && 'border-primary',
              )}
            >
              {!readOnly && <GripVertical aria-hidden="true" className="size-4 shrink-0 cursor-grab text-muted" />}
              <span className="w-5 shrink-0 text-center font-mono text-xs text-muted">{i + 1}</span>
              <div className="size-12 shrink-0 overflow-hidden rounded-[3px]">
                <ItemThumb item={m} />
              </div>
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="truncate text-xs font-semibold" title={m.filename}>
                  {m.filename}
                </span>
                <span className="font-mono text-micro text-muted">
                  {[m.width && m.height ? `${m.width} × ${m.height}` : null, m.content_type.replace(/^(image|video)\//, '').toUpperCase(), formatBytes(m.size)].filter(Boolean).join(' · ')}
                </span>
                {instagram && isImage(m) && (
                  <Input
                    aria-label={`Bildbeschreibung für Bild ${i + 1}`}
                    placeholder="Bildbeschreibung für Instagram (optional)"
                    className="h-6.5 text-xs"
                    value={m.alt_text}
                    readOnly={readOnly}
                    onChange={(e) => setAlt(i, e.target.value)}
                  />
                )}
              </div>
              {coverIndex !== null && isImage(m) && (
                <Button
                  size="icon-sm"
                  variant="ghost"
                  aria-pressed={coverIndex === i}
                  aria-label={coverIndex === i ? 'Titelbild für TikTok' : 'Als Titelbild für TikTok verwenden'}
                  title={coverIndex === i ? 'Titelbild für TikTok' : 'Als Titelbild für TikTok verwenden'}
                  disabled={readOnly}
                  onClick={() => setCover(i)}
                  className={cn(coverIndex === i && 'text-warning')}
                >
                  <Star fill={coverIndex === i ? 'currentColor' : 'none'} />
                </Button>
              )}
              {!readOnly && (
                <span className="flex shrink-0 flex-col">
                  <Button size="icon-sm" variant="ghost" aria-label={`Nach oben: ${m.filename}`} disabled={i === 0} onClick={() => move(i, i - 1)}>
                    ▲
                  </Button>
                  <Button size="icon-sm" variant="ghost" aria-label={`Nach unten: ${m.filename}`} disabled={i === items.length - 1} onClick={() => move(i, i + 1)}>
                    ▼
                  </Button>
                </span>
              )}
              {!readOnly && (
                <Button size="icon-sm" variant="ghost" aria-label={`Entfernen: ${m.filename}`} onClick={() => remove(i)}>
                  <Trash2 />
                </Button>
              )}
            </li>
          ))}
        </ol>
      )}
      {!readOnly && (
        <div className="flex flex-wrap items-center gap-2">
          <Button onClick={() => void add.fromComputer(imagesOnly)} disabled={add.busy || items.length >= max}>
            {add.busy ? <Spinner /> : <FolderOpen />}
            Vom Computer…
          </Button>
          <Button onClick={() => setAssetsOpen(true)} disabled={add.busy || items.length >= max}>
            <Library />
            Aus der Bibliothek…
          </Button>
          <span className="text-xs text-muted">
            {items.length} von {max} · Reihenfolge per Ziehen ändern
          </span>
        </div>
      )}
      <AssetDialog
        open={assetsOpen}
        onOpenChange={setAssetsOpen}
        imagesOnly={imagesOnly}
        onPick={(a) => {
          setAssetsOpen(false);
          void add.fromAsset(a);
        }}
      />
    </div>
  );
}

function PollEditor({ target, update, readOnly }: { target: TargetDraft; update: Update; readOnly: boolean }) {
  const options = (target.options as YouTubeOptions).poll_options ?? [];
  const set = (next: string[]) =>
    update((d) => {
      const t = d.targets[target.channel.id];
      if (!t) return d;
      return { ...d, targets: { ...d.targets, [target.channel.id]: { ...t, options: { ...(t.options as YouTubeOptions), poll_options: next } } } };
    });
  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-ui font-semibold">Umfrage (optional)</span>
      {options.map((o, i) => (
        <div key={i} className="flex items-center gap-2">
          <Input
            aria-label={`Antwort ${i + 1}`}
            placeholder={`Antwort ${i + 1}`}
            value={o}
            maxLength={POLL_OPTION_MAX}
            readOnly={readOnly}
            onChange={(e) => set(options.map((x, j) => (j === i ? e.target.value : x)))}
          />
          {!readOnly && (
            <Button size="icon-sm" variant="ghost" aria-label={`Antwort ${i + 1} entfernen`} onClick={() => set(options.filter((_, j) => j !== i))}>
              <X />
            </Button>
          )}
        </div>
      ))}
      {!readOnly && options.length < POLL_MAX && (
        <Button size="sm" className="self-start" onClick={() => set(options.length === 0 ? ['', ''] : [...options, ''])}>
          <Plus />
          {options.length === 0 ? 'Umfrage hinzufügen' : 'Antwort hinzufügen'}
        </Button>
      )}
      <span className="text-xs text-muted">2 bis 5 Antworten mit je höchstens 65 Zeichen. Eine Umfrage geht nicht zusammen mit Bildern.</span>
    </div>
  );
}

export function FormatSection({
  draft,
  update,
  readOnly,
  hubMessage,
}: {
  draft: Draft;
  update: Update;
  readOnly: boolean;
  /** Last refusal of the Hub when scheduling (its German platform message). */
  hubMessage?: string | null;
}) {
  const setKind = (kind: PostKind) =>
    update((d) => ({
      ...d,
      kind,
      targets: Object.fromEntries(Object.entries(d.targets).map(([id, t]) => [id, adaptOptions(t, kind)])),
    }));
  const youtube = enabledTargets(draft).filter((t) => t.channel.platform === 'youtube');

  return (
    <Card id="sec-format" aria-labelledby="sec-format-title">
      <CardHeader
        title={<span id="sec-format-title">Format</span>}
        actions={
          <Segmented
            name="post-kind"
            label="Format des Posts"
            className={cn(readOnly && 'pointer-events-none opacity-60')}
            value={draft.kind}
            onChange={(k) => !readOnly && setKind(k)}
            options={(['video', 'gallery', 'youtube_community'] as PostKind[]).map((k) => ({ value: k, label: KIND_LABEL[k] }))}
          />
        }
      />
      {draft.kind !== 'video' && (
        <CardBody className="flex flex-col gap-3.5">
          {hubMessage && (
            <Notice tone="danger" role="alert" title="Der Hub hat den Post nicht angenommen">
              {hubMessage}
            </Notice>
          )}
          {draft.kind === 'gallery' && (
            <p className="text-xs text-muted">
              Instagram: ein Bild wird ein Bildbeitrag oder eine Story, 2–20 Einträge ein Karussell (nur JPEG-Bilder). TikTok: Fotobeitrag mit 1–35 Fotos (JPEG oder WebP),
              ohne Clips. YouTube nimmt keine Bilder.
            </p>
          )}
          {draft.kind === 'youtube_community' && (
            <Notice tone="warning" title="Wird von Hand gepostet">
              YouTube erlaubt das automatische Posten von Community-Beiträgen nicht. Zum geplanten Termin erscheint der fertige Beitrag unter „Zu erledigen“ – mit Text, Bildern
              und einem Knopf, der YouTube Studio öffnet. Dort einfügen, posten und als erledigt markieren. Der Text ist die Beschreibung unter „Texte“.
            </Notice>
          )}
          <MediaItemsEditor draft={draft} update={update} readOnly={readOnly} imagesOnly={draft.kind === 'youtube_community'} />
          {draft.kind === 'youtube_community' &&
            youtube.map((t) => <PollEditor key={t.channel.id} target={t} update={update} readOnly={readOnly || draft.mediaItems.length > 0} />)}
        </CardBody>
      )}
    </Card>
  );
}
