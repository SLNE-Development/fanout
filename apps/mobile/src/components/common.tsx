import { Badge } from '@fanout/ui/components/badge';
import { Button, type ButtonProps } from '@fanout/ui/components/button';
import { PlatformDot } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { Film, ImageOff, MessageSquareText } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { type ChannelRef, mediaStreamUrl, type Post, type PostStatus } from '../api';
import { STATUS_LABEL, STATUS_TONE } from '../lib';

/** The shared button, sized for touch (44 px high). */
export function TouchButton({ className, ...props }: ButtonProps) {
  return <Button className={cn('h-11 rounded-md px-4 text-base [&_svg]:size-5', className)} {...props} />;
}

export function StatusBadge({ status, className }: { status: PostStatus; className?: string }) {
  return (
    <Badge tone={STATUS_TONE[status]} className={className}>
      {STATUS_LABEL[status]}
    </Badge>
  );
}

/** Channels as coloured dots with names, wrapping. */
export function ChannelList({ channels, compact = false, className }: { channels: ChannelRef[]; compact?: boolean; className?: string }) {
  if (channels.length === 0) return <span className={cn('text-xs text-muted', className)}>Noch kein Kanal</span>;
  return (
    <span className={cn('flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted', className)}>
      {channels.map((c) => (
        <PlatformDot key={c.id} platform={c.platform} label={compact ? undefined : c.display_name} />
      ))}
    </span>
  );
}

/**
 * A small preview: the cover image if the post has one, else a frame of the video (loaded only once the tile is
 * on screen, and only its metadata plus the first frame thanks to range requests).
 */
export function PostThumb({ post, className }: { post: Post; className?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const el = ref.current;
    if (!el || visible) return;
    if (!('IntersectionObserver' in window)) {
      setVisible(true);
      return;
    }
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        setVisible(true);
        observer.disconnect();
      }
    }, { rootMargin: '200px' });
    observer.observe(el);
    return () => observer.disconnect();
  }, [visible]);

  const cover = post.cover;
  // Galleries and community posts have no post video: their first entry stands in for it.
  const media = post.media ?? post.media_items?.[0] ?? null;
  const isVideo = media?.content_type.startsWith('video/');
  let content;
  if (failed || !media) {
    content = media ? (
      <ImageOff aria-hidden="true" className="size-5 text-muted" />
    ) : post.kind === 'youtube_community' ? (
      <MessageSquareText aria-hidden="true" className="size-5 text-muted" />
    ) : (
      <Film aria-hidden="true" className="size-5 text-muted" />
    );
  } else if (!visible) {
    content = null;
  } else if (cover?.kind === 'image') {
    content = <img src={mediaStreamUrl(cover.media_id)} alt="" className="size-full object-cover" onError={() => setFailed(true)} />;
  } else if (isVideo) {
    const t = cover?.kind === 'frame' ? cover.time_ms / 1000 : 0.5;
    content = (
      <video
        src={`${mediaStreamUrl(media.id)}#t=${t}`}
        preload="metadata"
        muted
        playsInline
        disablePictureInPicture
        tabIndex={-1}
        aria-hidden="true"
        className="pointer-events-none size-full object-cover"
        onError={() => setFailed(true)}
      />
    );
  } else {
    content = <img src={mediaStreamUrl(media.id)} alt="" className="size-full object-cover" onError={() => setFailed(true)} />;
  }

  return (
    <div ref={ref} className={cn('grid shrink-0 place-items-center overflow-hidden rounded-md bg-surface-sunken', className)}>
      {content}
    </div>
  );
}
