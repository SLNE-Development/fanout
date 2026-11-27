import { open } from '@tauri-apps/plugin-dialog';
import { useCallback } from 'react';
import { VIDEO_EXTENSIONS } from './constants';
import { hub, type Media } from './hub';
import { baseName, captureFrames, fileExt, localSrc, probeVideo, putThumb, rememberLocalMedia, thumbKey } from './media';
import { invalidatePosts } from './query';
import { useRouter } from './router';
import { useToast } from './toast';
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
    async (path: string, note?: string): Promise<Media> => {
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
      const media = await uploads.start<Media>({ kind: 'media', path, query, note });
      rememberLocalMedia(media.id, path);
      if (src) {
        void captureFrames(src, [0], 240).then(([frame]) => frame && putThumb(thumbKey(media.id, 0), frame));
      }
      return media;
    },
    [uploads],
  );
}

/** "Neuer Post": pick (or take a dropped) video → upload → create a draft → open the composer. */
export function useNewPost() {
  const upload = useMediaUpload();
  const { navigate } = useRouter();
  const { toast, fail } = useToast();

  return useCallback(
    async (droppedPath?: string) => {
      const path = droppedPath ?? (await pickVideo());
      if (!path) return;
      if (!VIDEO_EXTENSIONS.includes(fileExt(path))) {
        toast({ tone: 'error', title: 'Kein unterstütztes Video', description: 'Erlaubt sind MP4, MOV, M4V und WebM.' });
        return;
      }
      try {
        const media = await upload(path, 'Entwurf wird danach angelegt');
        const post = await hub.createPost({ title: baseName(path), description: '', media_id: media.id, targets: [] });
        invalidatePosts();
        toast({ tone: 'success', title: 'Entwurf angelegt', description: post.title });
        await navigate({ name: 'composer', postId: post.id });
      } catch (err) {
        if (err instanceof Error && 'code' in err && (err as { code: string }).code === 'canceled') return;
        fail('Neuer Post fehlgeschlagen', err);
      }
    },
    [upload, navigate, toast, fail],
  );
}
