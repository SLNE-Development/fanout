import { open } from '@tauri-apps/plugin-dialog';
import { useCallback } from 'react';
import { VIDEO_EXTENSIONS, VIDEO_FORMATS_LABEL } from './constants';
import { errorMessage, hub, type Media } from './hub';
import { baseName, captureFrames, fileExt, localSrc, probeVideo, putThumb, rememberLocalMedia, thumbKey } from './media';
import { settings as engineSettings } from './engine';
import { invalidatePosts } from './query';
import { sameRoute, useRouter, type Route } from './router';
import { useToast } from '@fanout/ui/components/toast';
import { useUploads } from './uploads';

export async function pickVideo(): Promise<string | null> {
  const picked = await open({ multiple: false, directory: false, filters: [{ name: 'Video', extensions: VIDEO_EXTENSIONS }] });
  return typeof picked === 'string' ? picked : null;
}

/**
 * Uploads a local video as Hub media, reading duration and size first. Also remembers the local file for
 * previews and caches a first-frame thumbnail.
 */
export function useMediaUpload() {
  const uploads = useUploads();
  return useCallback(
    async (path: string, options: { note?: string; id?: string } = {}): Promise<Media> => {
      let meta: Awaited<ReturnType<typeof probeVideo>> = null;
      let src: string | null = null;
      try {
        src = await localSrc(path);
        meta = await probeVideo(src);
      } catch {
        // Metadata is optional; the Hub accepts the upload without it.
      }
      const query: Record<string, string> = { filename: path.split(/[\\/]/).pop() ?? 'video' };
      if (meta) {
        query.duration_ms = String(meta.duration_ms);
        query.width = String(meta.width);
        query.height = String(meta.height);
      }
      const media = await uploads.start<Media>({ kind: 'media', path, query, note: options.note, id: options.id });
      rememberLocalMedia(media.id, path);
      // The user picked this file: the editor may use it for projects from the Hub too.
      void engineSettings.allowFile(path).catch(() => undefined);
      if (src) {
        void captureFrames(src, [0], 240).then(([frame]) => frame && putThumb(thumbKey(media.id, 0), frame));
      }
      return media;
    },
    [uploads],
  );
}

const isCanceled = (err: unknown) => err instanceof Error && 'code' in err && (err as { code: string }).code === 'canceled';

/**
 * "Neuer Post": pick (or take a dropped) video → upload → create a draft. The composer opens only if the user
 * is still on the screen where they started; otherwise a toast with "Öffnen" (and the upload list) offers to open it. If the
 * draft cannot be created after the upload, the upload list offers to try again with the uploaded media.
 */
export function useNewPost() {
  const upload = useMediaUpload();
  const uploads = useUploads();
  const { navigate, current } = useRouter();
  const { toast, fail } = useToast();

  const createDraft = useCallback(
    async (uploadId: string, media: Media, title: string, origin: Route) => {
      uploads.setFollowUp(uploadId, { state: 'pending', text: 'Entwurf wird angelegt…' });
      try {
        const post = await hub.createPost({ title, description: '', media_id: media.id, targets: [] });
        invalidatePosts();
        const openPost = () => void navigate({ name: 'composer', postId: post.id });
        uploads.setFollowUp(uploadId, { state: 'done', text: 'Entwurf angelegt', action: { label: 'Öffnen', run: openPost } });
        if (sameRoute(current(), origin)) {
          await navigate({ name: 'composer', postId: post.id });
        } else {
          // The user moved on while the upload ran – do not pull them away; offer to open it instead.
          toast({
            tone: 'success',
            title: 'Entwurf angelegt',
            description: `„${post.title || 'Ohne Titel'}“ ist bereit zum Bearbeiten.`,
            duration: 10_000,
            action: { label: 'Öffnen', onClick: openPost },
          });
        }
      } catch (err) {
        uploads.setFollowUp(uploadId, {
          state: 'error',
          text: `Entwurf nicht angelegt: ${errorMessage(err)}`,
          action: { label: 'Erneut versuchen', run: () => void createDraft(uploadId, media, title, current()) },
        });
        fail('Entwurf konnte nicht angelegt werden', err);
      }
    },
    [uploads, navigate, current, toast, fail],
  );

  return useCallback(
    async (droppedPath?: string) => {
      const origin = current();
      const path = droppedPath ?? (await pickVideo());
      if (!path) return;
      if (!VIDEO_EXTENSIONS.includes(fileExt(path))) {
        toast({ tone: 'error', title: 'Kein unterstütztes Video', description: `Erlaubt sind ${VIDEO_FORMATS_LABEL}.` });
        return;
      }
      const uploadId = crypto.randomUUID();
      let media: Media;
      try {
        media = await upload(path, { id: uploadId, note: 'Danach wird ein Entwurf angelegt' });
      } catch (err) {
        if (!isCanceled(err)) fail('Upload fehlgeschlagen', err);
        return;
      }
      await createDraft(uploadId, media, baseName(path), origin);
    },
    [upload, createDraft, current, toast, fail],
  );
}
