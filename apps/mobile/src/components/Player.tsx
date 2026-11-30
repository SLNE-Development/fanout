import { cn } from '@fanout/ui/cn';
import { Film, ListChecks } from 'lucide-react';
import { type RefObject, useEffect, useState } from 'react';
import { type Comment, mediaStreamUrl, type Post } from '../api';
import { formatTimecode } from '../lib';

/** Current playback position (ms) and play state of a video element, updated while it plays or seeks. */
export function usePlayback(ref: RefObject<HTMLVideoElement | null>, mediaId: string | undefined) {
  const [timeMs, setTimeMs] = useState(0);
  const [durationMs, setDurationMs] = useState(0);
  const [playing, setPlaying] = useState(false);

  useEffect(() => {
    const video = ref.current;
    if (!video) return;
    const onTime = () => setTimeMs(Math.round(video.currentTime * 1000));
    const onMeta = () => setDurationMs(Number.isFinite(video.duration) ? Math.round(video.duration * 1000) : 0);
    const onPlay = () => setPlaying(true);
    const onPause = () => setPlaying(false);
    video.addEventListener('timeupdate', onTime);
    video.addEventListener('seeked', onTime);
    video.addEventListener('loadedmetadata', onMeta);
    video.addEventListener('durationchange', onMeta);
    video.addEventListener('play', onPlay);
    video.addEventListener('pause', onPause);
    return () => {
      video.removeEventListener('timeupdate', onTime);
      video.removeEventListener('seeked', onTime);
      video.removeEventListener('loadedmetadata', onMeta);
      video.removeEventListener('durationchange', onMeta);
      video.removeEventListener('play', onPlay);
      video.removeEventListener('pause', onPause);
    };
  }, [ref, mediaId]);

  return { timeMs, durationMs, playing };
}

/** Jumps to a position and pauses there, so the commented frame can be looked at. */
export function seekTo(video: HTMLVideoElement | null, ms: number) {
  if (!video) return;
  video.pause();
  video.currentTime = ms / 1000;
}

/**
 * The post's video with native controls (fullscreen, AirPlay, PiP come for free) and a strip of comment markers
 * underneath. Streams from the Hub with range requests, so seeking works and Safari plays it.
 */
export function Player({
  post,
  videoRef,
  comments,
  timeMs,
  durationMs,
  onMarker,
}: {
  post: Post;
  videoRef: RefObject<HTMLVideoElement | null>;
  comments: Comment[];
  timeMs: number;
  durationMs: number;
  onMarker: (comment: Comment) => void;
}) {
  const media = post.media;
  const [failed, setFailed] = useState(false);

  if (!media && post.media_items?.length) return <Gallery post={post} />;
  if (!media && post.kind === 'youtube_community') return <CommunityPreview post={post} />;
  if (!media) {
    return (
      <div className="grid aspect-video place-items-center bg-surface-sunken text-muted">
        <span className="flex flex-col items-center gap-2 text-sm">
          <Film aria-hidden="true" className="size-7" />
          Noch kein Video hochgeladen
        </span>
      </div>
    );
  }

  const isImage = media.content_type.startsWith('image/');
  const poster = post.cover?.kind === 'image' ? mediaStreamUrl(post.cover.media_id) : undefined;
  const portrait = (media.height ?? 0) > (media.width ?? 0);
  const total = durationMs || media.duration_ms || 0;
  const markers = comments.filter((c) => c.timecode_ms !== null && !c.resolved);

  return (
    <div className="bg-black">
      {isImage ? (
        <img src={mediaStreamUrl(media.id)} alt={post.title} className="mx-auto max-h-[46dvh] w-full object-contain" />
      ) : failed ? (
        <div className="grid aspect-video place-items-center text-sm text-white/70">Das Video lässt sich nicht abspielen.</div>
      ) : (
        <video
          ref={videoRef}
          src={mediaStreamUrl(media.id) + (post.cover?.kind === 'frame' ? `#t=${post.cover.time_ms / 1000}` : '')}
          poster={poster}
          controls
          playsInline
          preload="metadata"
          onError={() => setFailed(true)}
          className={cn('mx-auto block w-full object-contain', portrait ? 'h-[46dvh]' : 'max-h-[46dvh]')}
        />
      )}
      {!isImage && total > 0 && (
        <div className="relative h-7 border-t border-white/10 bg-surface-sunken" aria-label="Kommentare im Video">
          <div className="absolute inset-y-0 left-0 bg-accent-soft" style={{ width: `${Math.min(100, (timeMs / total) * 100)}%` }} aria-hidden="true" />
          {markers.map((c) => (
            <button
              key={c.id}
              type="button"
              onClick={() => onMarker(c)}
              aria-label={`Zu ${formatTimecode(c.timecode_ms ?? 0)} springen: ${c.body}`}
              className="absolute top-0 grid h-7 w-7 -translate-x-1/2 cursor-pointer place-items-center"
              style={{ left: `${Math.min(100, ((c.timecode_ms ?? 0) / total) * 100)}%` }}
            >
              <span className="size-2.5 rounded-full border border-surface-sunken bg-warning" />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** The entries of a gallery (carousel, photo post) or community post, swiped sideways. */
function Gallery({ post }: { post: Post }) {
  const items = post.media_items ?? [];
  return (
    <div className="bg-black">
      <ul className="flex snap-x snap-mandatory overflow-x-auto" aria-label={`${items.length} ${items.length === 1 ? 'Bild' : 'Einträge'}`}>
        {items.map((item, i) => (
          <li key={`${item.id}-${i}`} className="relative w-full shrink-0 snap-center">
            {item.content_type.startsWith('video/') ? (
              <video src={mediaStreamUrl(item.id)} controls playsInline preload="metadata" className="mx-auto block max-h-[46dvh] w-full object-contain" />
            ) : (
              <img src={mediaStreamUrl(item.id)} alt={item.alt_text || `Bild ${i + 1}`} className="mx-auto block max-h-[46dvh] w-full object-contain" />
            )}
            {items.length > 1 && (
              <span className="absolute top-2 right-2 rounded-full bg-black/60 px-2 py-0.5 text-xs text-white">
                {i + 1} / {items.length}
              </span>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** A YouTube community post without images: its text and, if any, the poll answers. */
function CommunityPreview({ post }: { post: Post }) {
  const poll = post.targets.flatMap((t) => t.options.poll_options ?? []);
  return (
    <div className="flex max-h-[46dvh] flex-col gap-3 overflow-y-auto bg-surface-sunken px-safe py-4 text-sm">
      <p className="whitespace-pre-wrap">{post.description || post.title}</p>
      {poll.length > 0 && (
        <ul className="flex flex-col gap-1.5" aria-label="Umfrage">
          {poll.map((option) => (
            <li key={option} className="flex items-center gap-2 rounded-md border border-line bg-surface px-3 py-2">
              <ListChecks aria-hidden="true" className="size-4 text-muted" />
              {option}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
