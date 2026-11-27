import { useQuery } from '@tanstack/react-query';
import { Play } from 'lucide-react';
import { aspectLabel, formatDuration, tintFor } from '../lib/format';
import { hub, type Post } from '../lib/hub';
import { cachedBlobUrl, getThumb, thumbKey } from '../lib/media';
import { Thumb } from './ui';

/** Cover image of a post: an uploaded cover image, a cached frame thumbnail, or a tinted placeholder. */
export function usePostCover(post: Pick<Post, 'id' | 'media' | 'cover'>): string | null {
  const imageId = post.cover?.kind === 'image' ? post.cover.media_id : null;
  const image = useQuery({
    queryKey: ['media-blob', imageId],
    queryFn: () => cachedBlobUrl(hub.mediaContentPath(imageId!)),
    enabled: !!imageId,
    staleTime: Infinity,
    retry: false,
  });
  if (imageId) return image.data ?? null;
  if (!post.media) return null;
  const time = post.cover?.kind === 'frame' ? post.cover.time_ms : 0;
  return getThumb(thumbKey(post.media.id, time)) ?? getThumb(thumbKey(post.media.id, 0));
}

export function PostThumb({ post, className, showMeta = true }: { post: Pick<Post, 'id' | 'media' | 'cover'>; className?: string; showMeta?: boolean }) {
  const src = usePostCover(post);
  const media = post.media;
  const label = showMeta && media ? [formatDuration(media.duration_ms), aspectLabel(media.width, media.height)].filter((x) => x && x !== '–').join(' · ') : undefined;
  return (
    <Thumb src={src} tint={tintFor(post.id)} className={className} label={label || undefined}>
      <Play aria-hidden="true" className="size-4" />
    </Thumb>
  );
}
