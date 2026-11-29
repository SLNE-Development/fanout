/**
 * "Markenstimme": a short free text describing how the channel talks (tone, address, emojis, phrases to
 * avoid). It is a Studio setting on this computer – one default plus an optional text per channel – and is
 * quoted into the local AI prompts (captions, titles, hashtags).
 */
import { useSyncExternalStore } from 'react';

const KEY = 'fanout.ai.brandVoice';
export const BRAND_VOICE_MAX = 1000;

export type BrandVoices = { default: string; channels: Record<string, string> };

const listeners = new Set<() => void>();
let cache: BrandVoices | null = null;

function read(): BrandVoices {
  if (cache) return cache;
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? 'null') as Partial<BrandVoices> | null;
    cache = {
      default: typeof raw?.default === 'string' ? raw.default : '',
      channels: raw?.channels && typeof raw.channels === 'object' ? Object.fromEntries(Object.entries(raw.channels).filter(([, v]) => typeof v === 'string')) : {},
    };
  } catch {
    cache = { default: '', channels: {} };
  }
  return cache;
}

export function saveBrandVoices(next: BrandVoices) {
  const clean: BrandVoices = {
    default: next.default.slice(0, BRAND_VOICE_MAX),
    channels: Object.fromEntries(
      Object.entries(next.channels)
        .map(([id, v]) => [id, v.slice(0, BRAND_VOICE_MAX)] as const)
        .filter(([, v]) => v.trim()),
    ),
  };
  cache = clean;
  try {
    localStorage.setItem(KEY, JSON.stringify(clean));
  } catch {
    // Storage full – keep it for this session.
  }
  listeners.forEach((l) => l());
}

export function useBrandVoices(): BrandVoices {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    read,
  );
}

/** The voice for a set of channels: the first channel with its own text, else the default. */
export function brandVoiceFor(voices: BrandVoices, channelIds: string[]): string {
  for (const id of channelIds) {
    const v = voices.channels[id]?.trim();
    if (v) return v;
  }
  return voices.default.trim();
}
