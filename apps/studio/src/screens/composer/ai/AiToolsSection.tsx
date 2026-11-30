/**
 * Composer section "KI-Werkzeuge": thumbnail editor (cover before publishing, custom YouTube thumbnail
 * after), long → shorts and the title/thumbnail A/B tests of published YouTube videos.
 */
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { useToast } from '@fanout/ui/components/toast';
import { formatDuration } from '../../../lib/format';
import { ImagePlus, Scissors } from 'lucide-react';
import { useState } from 'react';
import { errorMessage, type Me, type Post } from '../../../lib/hub';
import { canOnChannel } from '../../../lib/permissions';
import { enabledTargets, type Draft } from '../draft';
import { AbTestsBlock } from './AbTests';
import { isUnsupported, thumbnails } from './api';
import { LONG_VIDEO_MS, ShortsFinder } from './ShortsFinder';
import { ThumbnailStudio, type ThumbnailResult } from './thumbnail/ThumbnailStudio';

export function AiToolsSection({ post, draft, update, readOnly, me }: { post: Post; draft: Draft; update: (fn: (d: Draft) => Draft) => void; readOnly: boolean; me: Me }) {
  const { toast, fail } = useToast();
  const [studio, setStudio] = useState(false);
  const [shorts, setShorts] = useState(false);
  const media = draft.media;
  const publishedYt = post.targets.filter((t) => t.channel.platform === 'youtube' && t.remote_id && (t.status === 'published' || t.status === 'processing'));
  const canSetYt = publishedYt.filter((t) => canOnChannel(me, 'post.publish', t.channel.id));
  const asCover = !readOnly;
  const long = (media?.duration_ms ?? 0) >= LONG_VIDEO_MS;
  const canCreate = me.permissions.includes('post.create') || Object.values(me.channel_permissions).some((p) => p.includes('post.create'));
  const coverTargets = [...new Set(enabledTargets(draft).map((t) => t.channel.platform))];

  if (!media) return null;

  const onThumbnail = async (r: ThumbnailResult) => {
    if (asCover) {
      update((d) => ({ ...d, cover: { kind: 'image', media_id: r.media.id } }));
      toast({
        tone: 'success',
        title: 'Thumbnail als Cover gesetzt',
        description: coverTargets.includes('tiktok') ? 'Gilt für YouTube und Instagram; TikTok nutzt ein Bild aus dem Video. Speichern nicht vergessen.' : 'Speichern nicht vergessen.',
      });
      return;
    }
    const failed: string[] = [];
    for (const t of canSetYt) {
      try {
        await thumbnails.setYouTube(post.id, t.id, r.media.id);
      } catch (err) {
        failed.push(
          `${t.channel.display_name}: ${isUnsupported(err) ? 'Dieser Hub kann eigene Thumbnails noch nicht setzen.' : errorMessage(err)}`,
        );
      }
    }
    if (failed.length) fail('Thumbnail nicht überall gesetzt', new Error(failed.join(' ')));
    else toast({ tone: 'success', title: 'Thumbnail auf YouTube gesetzt', description: 'YouTube zeigt es nach kurzer Zeit an. Eigene Thumbnails brauchen einen bestätigten Kanal.' });
  };

  const thumbAvailable = asCover || canSetYt.length > 0;

  return (
    <Card id="sec-ai" aria-labelledby="sec-ai-title">
      <CardHeader title={<span id="sec-ai-title">KI-Werkzeuge</span>} meta="laufen auf diesem Computer" />
      <CardBody className="flex flex-col gap-4">
        <div className="flex flex-wrap gap-2">
          {thumbAvailable && (
            <Button onClick={() => setStudio(true)}>
              <ImagePlus aria-hidden="true" />
              Thumbnail gestalten
            </Button>
          )}
          {long && canCreate && (
            <Button onClick={() => setShorts(true)} title={`Video ist ${formatDuration(media.duration_ms)} lang`}>
              <Scissors aria-hidden="true" />
              Shorts aus diesem Video
            </Button>
          )}
        </div>
        {!thumbAvailable && !long && publishedYt.length === 0 && <p className="text-xs text-muted">Für diesen Post gibt es gerade keine KI-Werkzeuge.</p>}
        <AbTestsBlock post={post} me={me} />
      </CardBody>
      {studio && (
        <ThumbnailStudio
          open
          onClose={() => setStudio(false)}
          mediaId={media.id}
          durationMs={media.duration_ms}
          title={draft.title || post.title}
          initialTimeMs={draft.cover?.kind === 'frame' ? draft.cover.time_ms : null}
          exportLabel={asCover ? 'Als Cover verwenden' : 'Auf YouTube setzen'}
          onExport={onThumbnail}
        />
      )}
      {shorts && <ShortsFinder post={post} media={media} channelIds={enabledTargets(draft).map((t) => t.channel.id)} onClose={() => setShorts(false)} />}
    </Card>
  );
}
