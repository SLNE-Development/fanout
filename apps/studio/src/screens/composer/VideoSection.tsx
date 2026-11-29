import { formatBytes } from '@fanout/ui/format';
import { Spinner } from '@fanout/ui/components/state';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Slider } from '@fanout/ui/components/slider';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { open } from '@tauri-apps/plugin-dialog';
import { Film, ImagePlus, Play, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { FieldHead } from '../../components/ui';
import { COVER_EXTENSIONS, COVER_MAX_BYTES, VIDEO_FORMATS_LABEL } from '../../lib/constants';
import { aspectLabel, formatDuration, formatTimecode } from '../../lib/format';
import { errorMessage, files, hub, type Cover, type Media } from '../../lib/hub';
import { cachedBlobUrl, captureFrames, fileName, localSrc, mediaPlaybackSrc, probeImage, putThumb, thumbKey } from '../../lib/media';
import { pickVideo, useMediaUpload } from '../../lib/newPost';
import { useToast } from '@fanout/ui/components/toast';
import { useUploads } from '../../lib/uploads';
import { registerPreviewVideo } from '../../lib/playerBus';

export const AUTO_LOAD_BYTES = 200 * 1024 * 1024;
const FRAME_COUNT = 6;

/** Resolves a playable URL for the media (local original or cached copy). */
export function usePlayback(media: Media | null, autoLoad: boolean) {
  const [state, setState] = useState<{ src: string | null; loading: boolean; error: string | null }>({ src: null, loading: false, error: null });
  const [requested, setRequested] = useState(false);
  const shouldLoad = !!media && (autoLoad || requested);

  useEffect(() => {
    if (!media || !shouldLoad) {
      setState({ src: null, loading: false, error: null });
      return;
    }
    let current = true;
    setState({ src: null, loading: true, error: null });
    mediaPlaybackSrc(media)
      .then((src) => current && setState({ src, loading: false, error: null }))
      .catch((err) => current && setState({ src: null, loading: false, error: errorMessage(err) }));
    return () => {
      current = false;
    };
  }, [media, shouldLoad]);

  return { ...state, requested: shouldLoad, request: () => setRequested(true) };
}

export function VideoSection({
  media,
  cover,
  readOnly,
  playback,
  onMediaChange,
  onCoverChange,
}: {
  media: Media | null;
  cover: Cover;
  readOnly: boolean;
  playback: ReturnType<typeof usePlayback>;
  onMediaChange: (media: Media) => void;
  onCoverChange: (cover: Cover) => void;
}) {
  const uploadMedia = useMediaUpload();
  const uploads = useUploads();
  const { fail } = useToast();
  const [replacing, setReplacing] = useState(false);
  const [uploadingCover, setUploadingCover] = useState(false);
  const [frames, setFrames] = useState<{ time: number; url: string | null }[]>([]);
  const [scrub, setScrub] = useState<number | null>(null);

  const duration = media?.duration_ms ?? null;
  const coverTime = cover?.kind === 'frame' ? cover.time_ms : null;

  // The slider shows the chosen frame; a value being dragged only lives until it is committed or a
  // thumbnail is picked, so it never sticks at an old position.
  const pickFrame = (time: number) => {
    setScrub(null);
    onCoverChange({ kind: 'frame', time_ms: time });
  };

  // Frame strip for the cover picker.
  useEffect(() => {
    if (!playback.src || !duration) {
      setFrames([]);
      return;
    }
    const times = Array.from({ length: FRAME_COUNT }, (_, i) => Math.round((duration * (i + 0.5)) / FRAME_COUNT / 100) * 100);
    let current = true;
    setFrames(times.map((time) => ({ time, url: null })));
    captureFrames(playback.src, times, 104).then((urls) => current && setFrames(times.map((time, i) => ({ time, url: urls[i] ?? null }))));
    return () => {
      current = false;
    };
  }, [playback.src, duration]);

  // Thumbnail of the chosen frame (when it is not in the strip, e.g. picked with the slider).
  const [coverThumb, setCoverThumb] = useState<string | null>(null);
  useEffect(() => {
    if (!playback.src || coverTime === null) {
      setCoverThumb(null);
      return;
    }
    let current = true;
    const timer = setTimeout(() => {
      void captureFrames(playback.src!, [coverTime], 240).then(([url]) => {
        if (!current) return;
        setCoverThumb(url ?? null);
        if (url && media) putThumb(thumbKey(media.id, coverTime), url);
      });
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [playback.src, coverTime, media]);

  const coverImageId = cover?.kind === 'image' ? cover.media_id : null;
  const coverImage = useQuery({
    queryKey: ['media-blob', coverImageId],
    queryFn: () => cachedBlobUrl(hub.mediaContentPath(coverImageId!)),
    enabled: !!coverImageId,
    staleTime: Infinity,
  });

  const replace = async () => {
    const path = await pickVideo();
    if (!path) return;
    setReplacing(true);
    try {
      const next = await uploadMedia(path);
      onMediaChange(next);
    } catch (err) {
      fail('Video konnte nicht hochgeladen werden', err);
    } finally {
      setReplacing(false);
    }
  };

  const pickCoverImage = async () => {
    const picked = await open({ multiple: false, filters: [{ name: 'JPEG oder PNG', extensions: COVER_EXTENSIONS }] });
    if (typeof picked !== 'string') return;
    setUploadingCover(true);
    try {
      if ((await files.size(picked)) > COVER_MAX_BYTES) {
        fail('Cover-Bild zu groß', new Error('YouTube akzeptiert Cover-Bilder (JPEG oder PNG) bis 50 MB.'));
        return;
      }
      const meta = await localSrc(picked).then(probeImage).catch(() => null);
      const query: Record<string, string> = { filename: fileName(picked) };
      if (meta) {
        query.width = String(meta.width);
        query.height = String(meta.height);
      }
      const image = await uploads.start<Media>({ kind: 'media', path: picked, query, note: 'Cover-Bild' });
      onCoverChange({ kind: 'image', media_id: image.id });
    } catch (err) {
      fail('Cover-Bild konnte nicht hochgeladen werden', err);
    } finally {
      setUploadingCover(false);
    }
  };

  const help =
    cover?.kind === 'image'
      ? 'Eigenes Bild gewählt – gilt für YouTube und Instagram, TikTok nimmt den ersten Frame.'
      : coverTime !== null
        ? `Frame bei ${formatTimecode(coverTime)} gewählt – gilt für alle Kanäle, eigenes Bild nur bei YouTube und Instagram.`
        : 'Noch kein Cover gewählt – die Plattformen nehmen dann ihren Standard-Frame.';

  return (
    <Card id="sec-video" aria-labelledby="sec-video-title">
      <CardHeader
        title={<span id="sec-video-title">Video</span>}
        meta={media?.filename}
        actions={
          !readOnly && (
            <Button variant="link" onClick={() => void replace()} disabled={replacing}>
              {replacing && <Spinner />}
              {media ? 'Video ersetzen' : 'Video auswählen'}
            </Button>
          )
        }
      />
      <CardBody className="flex gap-5">
        {!media ? (
          <div className="flex flex-1 flex-col items-center gap-2 py-8 text-center">
            <Film aria-hidden="true" className="size-8 text-muted" />
            <p className="font-semibold">Noch kein Video</p>
            <p className="text-xs text-muted">Wähle ein Video ({VIDEO_FORMATS_LABEL}) – es wird zum Hub hochgeladen.</p>
            {!readOnly && (
              <Button variant="primary" className="mt-1" onClick={() => void replace()} disabled={replacing}>
                {replacing ? 'Lädt hoch…' : 'Video auswählen'}
              </Button>
            )}
          </div>
        ) : (
          <>
            <div className="relative grid h-[234px] w-[132px] shrink-0 place-items-center overflow-hidden rounded-sm bg-surface-sunken text-muted">
              {playback.src ? (
                <video ref={registerPreviewVideo} src={playback.src} controls preload="metadata" crossOrigin="anonymous" className="size-full bg-black object-contain" aria-label="Videovorschau" />
              ) : playback.loading ? (
                <Spinner label="Video wird geladen" className="text-muted" />
              ) : (
                <button
                  type="button"
                  onClick={playback.request}
                  className="flex cursor-pointer flex-col items-center gap-1.5 border-0 bg-transparent p-2 text-center text-micro text-muted hover:text-text"
                >
                  <Play className="size-5" aria-hidden="true" />
                  {playback.error ? 'Erneut laden' : `Vorschau laden (${formatBytes(media.size)})`}
                </button>
              )}
              {!playback.src && duration !== null && (
                <span className="absolute right-1.5 bottom-1.5 rounded-[3px] bg-black/70 px-1.5 font-mono text-[10.5px] text-white">{formatDuration(duration)}</span>
              )}
            </div>
            <div className="flex min-w-0 flex-1 flex-col gap-4">
              <dl className="m-0 grid grid-cols-4 gap-2.5">
                {[
                  ['Auflösung', media.width && media.height ? `${media.width} × ${media.height}` : '–'],
                  ['Dauer', formatDuration(duration)],
                  ['Größe', formatBytes(media.size)],
                  ['Format', [aspectLabel(media.width, media.height), media.content_type.replace('video/', '').toUpperCase()].filter(Boolean).join(' · ')],
                ].map(([k, v]) => (
                  <div key={k} className="flex min-w-0 flex-col gap-0.5">
                    <dt className="text-xs text-muted">{k}</dt>
                    <dd className="m-0 truncate font-mono text-xs">{v}</dd>
                  </div>
                ))}
              </dl>
              {playback.error && <p className="text-xs text-danger">Vorschau nicht verfügbar: {playback.error}</p>}
              <div className="flex flex-col gap-1.5">
                <FieldHead label="Cover" hint="YouTube: thumbnails.set · TikTok: video_cover_timestamp_ms · Instagram: thumb_offset" />
                <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Cover auswählen">
                  {frames.map((f) => (
                    <button
                      key={f.time}
                      type="button"
                      disabled={readOnly}
                      aria-pressed={coverTime === f.time}
                      aria-label={`Frame bei ${formatTimecode(f.time)}`}
                      onClick={() => pickFrame(f.time)}
                      className={cn(
                        'h-[92px] w-[52px] shrink-0 cursor-pointer overflow-hidden rounded-[3px] border border-line bg-surface-sunken p-0 disabled:cursor-default',
                        coverTime === f.time && 'border-2 border-primary',
                      )}
                    >
                      {f.url && <img src={f.url} alt="" className="size-full object-cover" />}
                    </button>
                  ))}
                  {coverTime !== null && !frames.some((f) => f.time === coverTime) && (
                    <span className="h-[92px] w-[52px] shrink-0 overflow-hidden rounded-[3px] border-2 border-primary bg-surface-sunken" title={`Frame bei ${formatTimecode(coverTime)}`}>
                      {coverThumb && <img src={coverThumb} alt={`Gewählter Frame bei ${formatTimecode(coverTime)}`} className="size-full object-cover" />}
                    </span>
                  )}
                  {cover?.kind === 'image' && (
                    <span className="relative h-[92px] w-[52px] shrink-0 overflow-hidden rounded-[3px] border-2 border-primary bg-surface-sunken">
                      {coverImage.data && <img src={coverImage.data} alt="Eigenes Cover-Bild" className="size-full object-cover" />}
                      {!readOnly && (
                        <button
                          type="button"
                          aria-label="Eigenes Cover entfernen"
                          onClick={() => onCoverChange(null)}
                          className="absolute top-0.5 right-0.5 grid size-5 cursor-pointer place-items-center rounded-full border-0 bg-black/70 text-white"
                        >
                          <X className="size-3" />
                        </button>
                      )}
                    </span>
                  )}
                  {!readOnly && (
                    <Button className="h-[92px] w-[88px] flex-col justify-center text-center whitespace-normal" onClick={() => void pickCoverImage()} disabled={uploadingCover}>
                      {uploadingCover ? <Spinner /> : <ImagePlus />}
                      <span className="text-micro">Eigenes Bild</span>
                    </Button>
                  )}
                </div>
                {duration !== null && duration > 0 && playback.src && !readOnly && (
                  <div className="flex items-center gap-2.5 text-xs text-muted">
                    <span className="whitespace-nowrap">Genauer Frame</span>
                    <Slider
                      aria-label="Genauer Frame für das Cover"
                      min={0}
                      max={duration}
                      step={100}
                      value={scrub ?? coverTime ?? 0}
                      onChange={setScrub}
                      onCommit={pickFrame}
                      valueText={formatTimecode}
                      className="flex-1"
                    />
                    <span className="w-14 text-right font-mono">{formatTimecode(scrub ?? coverTime ?? 0)}</span>
                  </div>
                )}
                <span className="text-xs text-muted">{help}</span>
              </div>
            </div>
          </>
        )}
      </CardBody>
    </Card>
  );
}
