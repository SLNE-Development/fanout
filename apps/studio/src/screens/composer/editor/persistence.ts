/**
 * Where the project of a post lives.
 *
 * The Hub stores it as `posts.project` (sent with the normal post update, `project: object | null`). A Hub
 * that does not know the field yet leaves it out of its responses – then the Studio keeps the project in a
 * local cache keyed by post id and sends it along with the next save once the Hub accepts it.
 *
 * Trust: a project that came from the Hub may have been edited by teammates or agents, so the engine runs it
 * in restricted mode. A project created on this computer and never loaded back is trusted.
 */
import type { Trust } from '../../../lib/engine';
import type { Post } from '../../../lib/hub';
import { PROJECT_VERSION, type Project } from '../../../lib/project';
import { ensureIds } from './ops';

const KEY = 'fanout.projects';
const MAX_ENTRIES = 100;

type Entry = { project: Project; trust: Trust; /** Not yet stored in the Hub. */ pending: boolean; at: number };

function read(): Record<string, Entry> {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? '{}') as Record<string, Entry>;
  } catch {
    return {};
  }
}

function write(map: Record<string, Entry>) {
  const entries = Object.entries(map)
    .sort((a, b) => b[1].at - a[1].at)
    .slice(0, MAX_ENTRIES);
  try {
    localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(entries)));
  } catch {
    // Storage full: keep at least the newest entry.
    try {
      localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(entries.slice(0, 1))));
    } catch {
      // ignore
    }
  }
}

/** Whether this Hub stores projects (it returns the `project` key, even as null). */
export function hubStoresProjects(post: Post): boolean {
  return Object.prototype.hasOwnProperty.call(post, 'project');
}

function usable(p: unknown): p is Project {
  return !!p && typeof p === 'object' && (p as Project).version === PROJECT_VERSION && !!(p as Project).canvas;
}

export type LoadedProject = {
  project: Project | null;
  trust: Trust;
  /** The project exists only locally and should be sent with the next save. */
  pendingSync: boolean;
};

export function loadProject(post: Post): LoadedProject {
  const local = read()[post.id];
  if (hubStoresProjects(post)) {
    if (usable(post.project)) return { project: ensureIds(post.project), trust: 'restricted', pendingSync: false };
    if (local?.pending && usable(local.project)) return { project: ensureIds(local.project), trust: local.trust, pendingSync: true };
    return { project: null, trust: 'trusted', pendingSync: false };
  }
  // This Hub cannot store it yet: the local copy is all there is, nothing to send.
  if (local && usable(local.project)) return { project: ensureIds(local.project), trust: local.trust, pendingSync: false };
  return { project: null, trust: 'trusted', pendingSync: false };
}

/** After a save: clears the local copy when the Hub took the project, keeps it (pending) otherwise. */
export function rememberSaved(saved: Post, project: Project | null, trust: Trust) {
  const map = read();
  if (hubStoresProjects(saved)) {
    delete map[saved.id];
  } else if (project) {
    map[saved.id] = { project, trust, pending: true, at: Date.now() };
  } else {
    delete map[saved.id];
  }
  write(map);
}

export function forgetProject(postId: string) {
  const map = read();
  delete map[postId];
  write(map);
}
