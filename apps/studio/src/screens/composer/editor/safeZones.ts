/**
 * Areas of a vertical (9:16) frame that the platforms cover with their own interface. Rects are normalised to
 * the frame (0..1) and follow the current apps on a typical phone (Nov 2026); they are a guide for keeping
 * text, faces and logos visible, not pixel-exact.
 */
import type { Rect } from '../../../lib/project';

export type SafeZonePlatform = 'tiktok' | 'reels' | 'shorts';
export type SafeZone = { label: string; rect: Rect };

export const SAFE_ZONE_LABEL: Record<SafeZonePlatform, string> = { tiktok: 'TikTok', reels: 'Instagram Reels', shorts: 'YouTube Shorts' };

export const SAFE_ZONES: Record<SafeZonePlatform, SafeZone[]> = {
  tiktok: [
    { label: 'Reiter „Folge ich / Für dich“', rect: { x: 0, y: 0, w: 1, h: 0.08 } },
    { label: 'Profil, Likes, Kommentare, Teilen', rect: { x: 0.855, y: 0.36, w: 0.145, h: 0.5 } },
    { label: 'Name, Beschreibung, Sound', rect: { x: 0, y: 0.78, w: 0.855, h: 0.15 } },
    { label: 'Navigationsleiste', rect: { x: 0, y: 0.93, w: 1, h: 0.07 } },
  ],
  reels: [
    { label: 'Titel und Kamera', rect: { x: 0, y: 0, w: 1, h: 0.075 } },
    { label: 'Likes, Kommentare, Teilen, Audio', rect: { x: 0.85, y: 0.5, w: 0.15, h: 0.4 } },
    { label: 'Konto, Beschreibung, Audio', rect: { x: 0, y: 0.8, w: 0.85, h: 0.12 } },
    { label: 'Navigationsleiste', rect: { x: 0, y: 0.92, w: 1, h: 0.08 } },
  ],
  shorts: [
    { label: 'Suche und Menü', rect: { x: 0, y: 0, w: 1, h: 0.065 } },
    { label: 'Likes, Kommentare, Teilen, Remix', rect: { x: 0.84, y: 0.42, w: 0.16, h: 0.46 } },
    { label: 'Titel, Kanal, Abonnieren', rect: { x: 0, y: 0.8, w: 0.84, h: 0.12 } },
    { label: 'Navigationsleiste', rect: { x: 0, y: 0.92, w: 1, h: 0.08 } },
  ],
};
