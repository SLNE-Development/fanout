/**
 * Named subtitle styles (Studio setting `subtitle_presets`) and the per-channel default style
 * (`channel_defaults[channelId].subtitle_style`).
 */
import type { MediaSettings } from '../../../../../lib/engine';
import type { SubtitleStyle } from '../../../../../lib/project';
import { useEngineSettings } from '../../../../MediaSettings';
import { BUILTIN_PRESETS, type StylePreset } from './style';

function isPreset(v: unknown): v is StylePreset {
  const p = v as StylePreset;
  return !!p && typeof p === 'object' && typeof p.id === 'string' && typeof p.name === 'string' && !!p.style && typeof p.style === 'object';
}

export function savedPresets(settings: MediaSettings | undefined): StylePreset[] {
  return (settings?.subtitle_presets ?? []).filter(isPreset).map((p) => ({ ...p, builtin: false }));
}

export function channelSubtitleStyle(settings: MediaSettings | undefined, channelId: string): SubtitleStyle | null {
  const raw = settings?.channel_defaults?.[channelId] as { subtitle_style?: SubtitleStyle } | undefined;
  return raw?.subtitle_style && typeof raw.subtitle_style === 'object' ? raw.subtitle_style : null;
}

/** First channel (in order) with a default subtitle style. */
export function defaultStyleFor(settings: MediaSettings | undefined, channelIds: string[]): SubtitleStyle | null {
  for (const id of channelIds) {
    const s = channelSubtitleStyle(settings, id);
    if (s) return s;
  }
  return null;
}

const strip = (p: StylePreset) => ({ id: p.id, name: p.name, style: p.style });

export function useSubtitlePresets() {
  const settings = useEngineSettings();
  const saved = savedPresets(settings.data);
  const all = [...BUILTIN_PRESETS, ...saved];

  const savePreset = async (name: string, style: SubtitleStyle) => {
    const current = savedPresets(settings.data);
    const existing = current.find((p) => p.name.toLocaleLowerCase('de-DE') === name.toLocaleLowerCase('de-DE'));
    const preset: StylePreset = { id: existing?.id ?? `preset_${crypto.randomUUID().slice(0, 8)}`, name, style };
    const list = existing ? current.map((p) => (p.id === existing.id ? preset : p)) : [...current, preset];
    await settings.save({ subtitle_presets: list.map(strip) });
    return preset;
  };

  const removePreset = async (id: string) => {
    await settings.save({ subtitle_presets: savedPresets(settings.data).filter((p) => p.id !== id).map(strip) });
  };

  const setChannelStyle = async (channelId: string, style: SubtitleStyle | null) => {
    const defaults = { ...(settings.data?.channel_defaults ?? {}) };
    const entry = { ...((defaults[channelId] as Record<string, unknown> | undefined) ?? {}) };
    if (style) entry.subtitle_style = style;
    else delete entry.subtitle_style;
    defaults[channelId] = entry;
    await settings.save({ channel_defaults: defaults });
  };

  return { settings, all, saved, savePreset, removePreset, setChannelStyle };
}
