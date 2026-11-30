/**
 * Connects the composer's preview player with panels that need its position (timecode comments): the player
 * registers its <video> element, panels read the current time and ask it to seek.
 */

let element: HTMLVideoElement | null = null;
let pendingSeek: number | null = null;
const listeners = new Set<() => void>();

function emit() {
  for (const l of listeners) l();
}

/** Ref callback for the preview <video>. */
export function registerPreviewVideo(el: HTMLVideoElement | null) {
  if (el === element) return;
  element = el;
  if (el && pendingSeek !== null) {
    const ms = pendingSeek;
    pendingSeek = null;
    const apply = () => {
      el.currentTime = ms / 1000;
    };
    if (el.readyState >= 1) apply();
    else el.addEventListener('loadedmetadata', apply, { once: true });
  }
  emit();
}

/** Whether a preview player is on screen right now. */
export function hasPreviewPlayer(): boolean {
  return element !== null;
}

/** Current position in ms, or null without a player. */
export function previewTimeMs(): number | null {
  return element ? Math.round(element.currentTime * 1000) : null;
}

/** Jumps the player to `ms` (remembered until a player registers) and scrolls it into view. */
export function seekPreview(ms: number) {
  if (!element) {
    pendingSeek = ms;
    return false;
  }
  element.currentTime = ms / 1000;
  element.pause();
  element.scrollIntoView({ behavior: 'smooth', block: 'center' });
  return true;
}

export function subscribePreview(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
