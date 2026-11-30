import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Segmented } from '@fanout/ui/components/misc';
import { TabPanel, Tabs } from '@fanout/ui/components/tabs';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { Bookmark, CircleAlert, CircleCheck, Heart, MessageCircle, Music, Send, Share2, TriangleAlert, X } from 'lucide-react';
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { Dock } from '../../components/Shell';
import { PlatformLabel } from '../../components/ui';
import { tintFor } from '../../lib/format';
import { hub, PLATFORMS, type InstagramOptions, type Platform, type YouTubeOptions } from '../../lib/hub';
import { cachedBlobUrl, captureFrames, getThumb, thumbKey } from '../../lib/media';
import { enabledTargets, textFor, type Check, type Draft, type TargetDraft } from './draft';

function usePreviewImage(draft: Draft, playbackSrc: string | null): string | null {
  const imageId = draft.cover?.kind === 'image' ? draft.cover.media_id : null;
  const image = useQuery({
    queryKey: ['media-blob', imageId],
    queryFn: () => cachedBlobUrl(hub.mediaContentPath(imageId!)),
    enabled: !!imageId,
    staleTime: Infinity,
  });
  const time = draft.cover?.kind === 'frame' ? draft.cover.time_ms : 0;
  const mediaId = draft.media?.id ?? null;
  const [frame, setFrame] = useState<string | null>(null);

  useEffect(() => {
    if (imageId || !mediaId) return;
    const cached = getThumb(thumbKey(mediaId, time));
    setFrame(cached);
    if (cached || !playbackSrc) return;
    let current = true;
    const timer = setTimeout(() => {
      void captureFrames(playbackSrc, [time], 240).then(([url]) => current && url && setFrame(url));
    }, 300);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [imageId, mediaId, time, playbackSrc]);

  return imageId ? (image.data ?? null) : frame;
}

function truncate(text: string, max: number): { text: string; more: boolean } {
  const flat = text.replace(/\s+/g, ' ').trim();
  return flat.length > max ? { text: `${flat.slice(0, max).trimEnd()} …`, more: true } : { text: flat, more: false };
}

function Phone({ platform, target, draft, image }: { platform: Platform; target: TargetDraft | undefined; draft: Draft; image: string | null }) {
  const name = target?.channel.display_name ?? 'dein Kanal';
  const handle = name.startsWith('@') ? name : platform === 'youtube' ? name : `@${name}`;
  const caption = target ? textFor(draft, target) : draft.description;
  const landscape = !!draft.media?.width && !!draft.media.height && draft.media.width > draft.media.height;
  const ig = target?.options as InstagramOptions | undefined;
  const yt = target?.options as YouTubeOptions | undefined;
  const story = platform === 'instagram' && ig?.media_type === 'STORIES';
  const title = platform === 'youtube' ? (draft.perPlatformText && yt?.title?.trim()) || draft.title : '';
  const cap = truncate(platform === 'youtube' ? title : caption, platform === 'youtube' ? 90 : 110);
  const audio = platform === 'instagram' ? ig?.audio_name || `Originalton – ${name.replace(/^@/, '')}` : `Originalton – ${name.replace(/^@/, '')}`;
  const actions =
    platform === 'instagram' ? [Heart, MessageCircle, Send, Bookmark] : platform === 'tiktok' ? [Heart, MessageCircle, Bookmark, Share2] : [Heart, MessageCircle, Share2];

  return (
    <div
      aria-hidden="true"
      className="relative h-[426px] w-[240px] overflow-hidden rounded-[18px] border border-line-strong text-white"
      style={{ background: tintFor(draft.media?.id ?? 'preview', 'black') }}
    >
      {image && <img src={image} alt="" className={cn('absolute inset-0 size-full', landscape ? 'object-contain' : 'object-cover')} />}
      {landscape && !image && <div className="absolute inset-x-0 top-1/2 h-[135px] -translate-y-1/2 bg-black/30" />}
      <div className="absolute inset-x-0 top-0 flex items-center justify-between px-3 pt-2.5 text-micro font-semibold drop-shadow">
        <span>{platform === 'youtube' ? 'Shorts' : platform === 'instagram' ? (story ? name : 'Reels') : 'Für dich'}</span>
        {story && <span className="h-0.5 flex-1 rounded-full bg-white/60 ml-2" />}
      </div>
      {!story && (
        <div className="absolute right-2.5 bottom-[96px] flex flex-col items-center gap-3.5">
          {actions.map((Icon, i) => (
            <span key={i} className="grid size-[30px] place-items-center rounded-full bg-white/18">
              <Icon className="size-4" />
            </span>
          ))}
        </div>
      )}
      {!story && (
        <div className="absolute inset-x-0 bottom-0 bg-black/55 py-3.5 pr-[52px] pl-3 text-[11.5px] leading-[1.45]">
          <div className="flex items-center gap-2">
            <b>{handle}</b>
            {platform === 'youtube' && <span className="rounded-full bg-white px-2 py-px text-[10px] font-semibold text-black">Abonnieren</span>}
          </div>
          {cap.text && (
            <p className="mt-0.5 break-words">
              {cap.text}
              {cap.more && <b> mehr</b>}
            </p>
          )}
          {platform !== 'youtube' && (
            <p className="mt-0.5 flex items-center gap-1 opacity-85">
              <Music className="size-3" />
              <span className="truncate">{audio}</span>
            </p>
          )}
        </div>
      )}
    </div>
  );
}

const CHECK_ICON = { ok: CircleCheck, warn: TriangleAlert, error: CircleAlert };
const CHECK_TONE = { ok: 'text-success', warn: 'text-warning', error: 'text-danger' };

export function PreviewDock({
  draft,
  checks,
  playbackSrc,
  onClose,
  comments,
}: {
  draft: Draft;
  checks: Check[];
  playbackSrc: string | null;
  onClose: () => void;
  /** Review comments tab (screens/composer/comments). */
  comments?: { open: number; panel: ReactNode };
}) {
  const [tab, setTab] = useState<'preview' | 'checks' | 'comments'>('preview');
  const targets = enabledTargets(draft);
  const platforms = useMemo(() => {
    const active = PLATFORMS.filter((p) => targets.some((t) => t.channel.platform === p));
    return active.length > 0 ? active : PLATFORMS;
  }, [targets]);
  const [platform, setPlatform] = useState<Platform>(platforms[0] ?? 'tiktok');
  const current = platforms.includes(platform) ? platform : (platforms[0] ?? 'tiktok');
  const image = usePreviewImage(draft, playbackSrc);
  const issues = checks.filter((c) => c.level !== 'ok').length;
  const sorted = [...checks].sort((a, b) => ['error', 'warn', 'ok'].indexOf(a.level) - ['error', 'warn', 'ok'].indexOf(b.level));
  const hint =
    current === 'tiktok'
      ? 'Schematische Vorschau – Position von Text und Buttons wie in der TikTok-App.'
      : current === 'instagram'
        ? 'Schematische Vorschau – so ungefähr erscheint das Reel im Feed.'
        : 'Schematische Vorschau – YouTube Shorts zeigt den Titel statt der Beschreibung.';

  return (
    <Dock label="Vorschau und Checks">
      <Tabs
        label="Dock"
        value={tab}
        onChange={setTab}
        listClassName="border-b border-line px-3 pt-3 pb-2"
        actions={
          <Button variant="ghost" size="icon" aria-label="Dock schließen" onClick={onClose}>
            <X />
          </Button>
        }
        tabs={[
            { value: 'preview', label: 'Vorschau' },
            {
              value: 'checks',
              label: (
                <>
                  Checks
                  {issues > 0 && (
                    <Badge tone={checks.some((c) => c.level === 'error') ? 'danger' : 'warning'} className="h-[17px] px-1.5">
                      {issues}
                    </Badge>
                  )}
                </>
              ),
            },
            ...(comments
              ? [
                  {
                    value: 'comments' as const,
                    label: (
                      <>
                        Kommentare
                        {comments.open > 0 && (
                          <Badge tone="accent" className="h-[17px] px-1.5">
                            {comments.open}
                          </Badge>
                        )}
                      </>
                    ),
                  },
                ]
              : []),
          ]}
      >
        {comments && <TabPanel value="comments">{comments.panel}</TabPanel>}
        <TabPanel value="preview" className="flex flex-col items-center gap-3.5 p-3.5">
          <Segmented
            name="preview-platform"
            label="Plattform der Vorschau"
            value={current}
            onChange={setPlatform}
            options={platforms.map((p) => ({ value: p, label: <PlatformLabel platform={p} /> }))}
          />
          <Phone platform={current} target={targets.find((t) => t.channel.platform === current)} draft={draft} image={image} />
          <p className="text-center text-xs text-muted">{hint}</p>
        </TabPanel>
        <TabPanel value="checks">
      <ul className="m-0 list-none p-0" aria-label="Checks">
        {sorted.map((c, i) => {
          const Icon = CHECK_ICON[c.level];
          return (
            <li key={i} className={cn('flex items-start gap-2.5 px-3.5 py-2.5 text-ui', i > 0 && 'border-t border-line')}>
              <Icon aria-label={c.level === 'ok' ? 'in Ordnung' : c.level === 'warn' ? 'Hinweis' : 'Fehler'} className={cn('mt-0.5 size-3.5 shrink-0', CHECK_TONE[c.level])} />
              <span>{c.text}</span>
            </li>
          );
        })}
        {sorted.length === 0 && <li className="px-3.5 py-2.5 text-xs text-muted">Keine Checks.</li>}
      </ul>
        </TabPanel>
      </Tabs>
    </Dock>
  );
}
