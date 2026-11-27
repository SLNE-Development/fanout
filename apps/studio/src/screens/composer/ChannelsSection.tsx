import { Badge } from '@fanout/ui/components/badge';
import { Card, CardHeader, CardRow } from '@fanout/ui/components/card';
import { EmptyState, PLATFORM_LABEL, PlatformDot } from '@fanout/ui/components/misc';
import { Switch } from '@fanout/ui/components/switch';
import { Radio } from 'lucide-react';
import { YOUTUBE_SHORT_MAX_MS } from '../../lib/constants';
import type { Channel, ChannelRef, ChannelStatus, InstagramOptions, Me, TikTokCreatorInfo } from '../../lib/hub';
import { canOnChannel } from '../../lib/permissions';
import { ErrorState, LoadingState } from '../../components/ui';
import { newTarget, type Draft } from './draft';

type ChannelLike = ChannelRef & { status?: ChannelStatus };

/** All channels the user may see, plus channels the post already targets (even if no longer listed). */
export function channelList(channels: Channel[] | undefined, draft: Draft): ChannelLike[] {
  const list: ChannelLike[] = [...(channels ?? [])];
  for (const t of Object.values(draft.targets)) if (!list.some((c) => c.id === t.channel.id)) list.push(t.channel);
  return list;
}

function formatBadge(channel: ChannelLike, draft: Draft, info: TikTokCreatorInfo | undefined) {
  if (channel.status === 'expired') return <Badge tone="danger">Zugang abgelaufen</Badge>;
  if (channel.status === 'expiring') return <Badge tone="warning">Zugang läuft ab</Badge>;
  const media = draft.media;
  if (channel.platform === 'youtube') {
    const vertical = media?.width && media.height ? media.height > media.width : true;
    const short = (media?.duration_ms ?? 0) <= YOUTUBE_SHORT_MAX_MS && vertical;
    return <Badge tone="muted">{short ? 'Short · ≤ 3 min · 9:16' : 'Video'}</Badge>;
  }
  if (channel.platform === 'instagram') {
    const t = draft.targets[channel.id];
    const type = (t?.options as InstagramOptions | undefined)?.media_type ?? 'REELS';
    return <Badge tone="muted">{type === 'STORIES' ? 'Story' : 'Reel'}</Badge>;
  }
  return info ? <Badge tone="muted">@{info.creator_username}</Badge> : null;
}

export function ChannelsSection({
  channels,
  loading,
  error,
  onRetry,
  draft,
  update,
  readOnly,
  me,
  creatorInfo,
}: {
  channels: Channel[] | undefined;
  loading: boolean;
  error: unknown;
  onRetry: () => void;
  draft: Draft;
  update: (fn: (d: Draft) => Draft) => void;
  readOnly: boolean;
  me: Me;
  creatorInfo: Record<string, TikTokCreatorInfo | undefined>;
}) {
  const list = channelList(channels, draft);
  const active = list.filter((c) => draft.targets[c.id]?.enabled).length;

  const toggle = (channel: ChannelLike, on: boolean) =>
    update((d) => {
      const existing = d.targets[channel.id];
      let target = existing ? { ...existing, enabled: on } : newTarget(channel);
      if (on && d.perPlatformText && typeof (target.options as { description?: string }).description !== 'string') {
        target = { ...target, options: { ...target.options, description: d.description } };
      }
      return { ...d, targets: { ...d.targets, [channel.id]: target } };
    });

  return (
    <Card id="sec-channels" aria-labelledby="sec-channels-title">
      <CardHeader title={<span id="sec-channels-title">Kanäle</span>} meta={list.length > 0 ? `${active} von ${list.length} aktiv` : undefined} />
      {loading && list.length === 0 ? (
        <LoadingState label="Kanäle werden geladen…" className="border-t border-line py-6" />
      ) : error && list.length === 0 ? (
        <ErrorState error={error} onRetry={onRetry} title="Kanäle konnten nicht geladen werden" className="border-t border-line" />
      ) : list.length === 0 ? (
        <div className="border-t border-line">
          <EmptyState icon={<Radio />} title="Keine Kanäle" description="Im Hub ist noch kein Kanal verbunden, oder du hast auf keinen Kanal Zugriff." />
        </div>
      ) : (
        list.map((channel) => {
          const enabled = !!draft.targets[channel.id]?.enabled;
          const allowed = canOnChannel(me, 'post.create', channel.id) || canOnChannel(me, 'post.edit.any', channel.id) || enabled;
          return (
            <CardRow key={channel.id}>
              <label className="flex min-w-0 cursor-pointer items-center gap-3">
                <Switch
                  checked={enabled}
                  disabled={readOnly || !allowed}
                  onCheckedChange={(v) => toggle(channel, v)}
                  aria-label={`${PLATFORM_LABEL[channel.platform]} – ${channel.display_name}`}
                />
                <PlatformDot platform={channel.platform} className="font-semibold" />
                <span className="truncate text-muted">{channel.display_name}</span>
              </label>
              <div className="ml-auto flex items-center gap-2.5">
                {!allowed && <span className="text-xs text-muted">keine Berechtigung</span>}
                {formatBadge(channel, draft, creatorInfo[channel.id])}
              </div>
            </CardRow>
          );
        })
      )}
    </Card>
  );
}
