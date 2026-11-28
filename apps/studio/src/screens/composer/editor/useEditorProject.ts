/**
 * The composer's handle on the editor project: load it with the post, create it from the post's video when the
 * user opens the editor, report dirty state for the composer's save button and navigation guard, and hand the
 * project to the post update.
 */
import { useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useRef, useState } from 'react';
import { media as engineMedia, settings as engineSettings, type Trust } from '../../../lib/engine';
import type { Media, Post } from '../../../lib/hub';
import type { Project } from '../../../lib/project';
import { applyDefaults, defaultsFor, projectFromMedia, sanitizeDefaults } from './defaults';
import { hubStoresProjects, loadProject, rememberSaved } from './persistence';
import { rememberName, resolveSource } from './resolve';
import { useProjectStore, type ProjectStore } from './store';

export type EditorProject = {
  store: ProjectStore;
  trust: Trust;
  /** Unsaved edits, or a project that only exists locally and still has to reach the Hub. */
  dirty: boolean;
  /** Creates the project from the post's video (plus channel defaults) if there is none yet. */
  ensure: (media: Media | null, channelIds: string[]) => Promise<Project | null>;
  /** Fields for the post update (empty when the project is unchanged). */
  forSave: () => { project?: Project | null };
  /**
   * When only the project changed and this Hub cannot store projects, keeps it locally instead of sending an
   * update that would change nothing (and reset an approval). Returns true when it did.
   */
  saveLocally: (post: Post) => boolean;
  /** Call with the Hub's answer after a successful save. */
  afterSave: (saved: Post) => void;
  /** New post data from the server (polling, another editor); replaces the project when nothing is pending. */
  sync: (post: Post) => void;
  /** Throws away local changes (back to the last saved project). */
  discard: () => void;
};

export function useEditorProject(post: Post): EditorProject {
  const initial = useRef(loadProject(post));
  const store = useProjectStore(initial.current.project);
  const [trust, setTrust] = useState<Trust>(initial.current.trust);
  const [pendingSync, setPendingSync] = useState(initial.current.pendingSync);
  const settings = useQuery({ queryKey: ['engine', 'settings'], queryFn: engineSettings.get, staleTime: Infinity });
  const lastSaved = useRef<Project | null>(initial.current.project);
  const dirty = store.dirty || pendingSync;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  useEffect(() => {
    if (post.media) rememberName({ kind: 'media', id: post.media.id }, post.media.filename);
  }, [post.media]);

  const ensure = useCallback(
    async (media: Media | null, channelIds: string[]) => {
      if (store.project) return store.project;
      if (!media) return null;
      rememberName({ kind: 'media', id: media.id }, media.filename);
      let fps = 30;
      let project = projectFromMedia(media, fps);
      const s = settings.data ?? (await engineSettings.get().catch(() => undefined));
      const d = defaultsFor(s, channelIds);
      // Only safe sources (asset/media ids, files the user picked) from the defaults – so the new project can
      // stay trusted. Anything else (e.g. an old entry with a foreign path) is left out.
      if (d) project = applyDefaults(project, sanitizeDefaults(d.defaults, s?.picked_files ?? []).defaults);
      // Frame rate from the file when the engine can read it (best effort, the default works too).
      try {
        const info = await engineMedia.probe(await resolveSource({ kind: 'media', id: media.id }, 'trusted'), 'trusted');
        fps = info.video?.fps ?? fps;
        if (info.video) {
          project = {
            ...project,
            canvas: { width: info.video.display_width - (info.video.display_width % 2), height: info.video.display_height - (info.video.display_height % 2), fps: Math.round(fps * 100) / 100 },
            video: (project.video ?? []).map((c) => ({ ...c, out_ms: info.duration_ms || c.out_ms })),
          };
        }
      } catch {
        // No ffmpeg yet or file not reachable – the Hub's metadata is enough to start.
      }
      store.reset(project);
      lastSaved.current = null;
      setTrust('trusted');
      // A fresh project is not "unsaved" until the user changes something.
      return project;
    },
    [store, settings.data],
  );

  const forSave = useCallback((): { project?: Project | null } => (dirtyRef.current ? { project: store.project } : {}), [store.project]);

  const afterSave = useCallback(
    (saved: Post) => {
      rememberSaved(saved, store.project, trust);
      lastSaved.current = store.project;
      store.markSaved();
      // Either the Hub has it now, or it cannot store it and the local copy is up to date.
      setPendingSync(false);
    },
    [store, trust],
  );

  const saveLocally = useCallback(
    (current: Post) => {
      if (hubStoresProjects(current) || !store.dirty) return false;
      rememberSaved(current, store.project, trust);
      lastSaved.current = store.project;
      store.markSaved();
      return true;
    },
    [store, trust],
  );

  const sync = useCallback(
    (next: Post) => {
      if (dirtyRef.current) return;
      const loaded = loadProject(next);
      if (!loaded.project && store.project && !Object.prototype.hasOwnProperty.call(next, 'project')) return;
      if (JSON.stringify(loaded.project) === JSON.stringify(store.project)) return;
      store.reset(loaded.project);
      lastSaved.current = loaded.project;
      setTrust(loaded.trust);
      setPendingSync(loaded.pendingSync);
    },
    [store],
  );

  const discard = useCallback(() => {
    store.reset(lastSaved.current);
    setPendingSync(false);
  }, [store]);

  return { store, trust, dirty, ensure, forSave, saveLocally, afterSave, sync, discard };
}
