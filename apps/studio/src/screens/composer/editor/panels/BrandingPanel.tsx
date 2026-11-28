import { Button } from '@fanout/ui/components/button';
import { Select } from '@fanout/ui/components/select';
import { useToast } from '@fanout/ui/components/toast';
import { Film, ImagePlus, Star, X } from 'lucide-react';
import { useState } from 'react';
import { ChannelLabel } from '../../../../components/ui';
import { formatDuration } from '../../../../lib/format';
import type { ClipRef, Corner, MediaSource, Project } from '../../../../lib/project';
import { useEngineSettings } from '../../../MediaSettings';
import { AssetPicker, type PickedFile } from '../AssetPicker';
import { channelDefaults, sanitizeDefaults, type ChannelDefaults } from '../defaults';
import { useEditor } from '../EditorContext';
import { Hint, PanelSection, SliderRow, formatPercent } from './common';

const CORNERS: { value: Corner; label: string }[] = [
  { value: 'top_left', label: 'Oben links' },
  { value: 'top_right', label: 'Oben rechts' },
  { value: 'bottom_left', label: 'Unten links' },
  { value: 'bottom_right', label: 'Unten rechts' },
  { value: 'center', label: 'Mitte' },
];

const names = new Map<string, string>();
const keyOf = (s: MediaSource) => (s.kind === 'path' ? s.path : `${s.kind}:${s.id}`);
const nameOf = (s: MediaSource) => names.get(keyOf(s)) ?? (s.kind === 'path' ? (s.path.split(/[\\/]/).pop() ?? s.path) : 'Datei aus der Bibliothek');

function RefRow({ label, value, onPick, onClear, readOnly }: { label: string; value: ClipRef | null | undefined; onPick: () => void; onClear: () => void; readOnly: boolean }) {
  return (
    <div className="flex items-center gap-2 text-xs">
      <span className="w-14 shrink-0 text-muted">{label}</span>
      {value ? (
        <>
          <span className="min-w-0 flex-1 truncate" title={nameOf(value.source)}>
            {nameOf(value.source)}
          </span>
          <Button size="icon-sm" variant="ghost" aria-label={`${label} entfernen`} onClick={onClear} disabled={readOnly}>
            <X />
          </Button>
        </>
      ) : (
        <span className="flex-1 text-muted">keins</span>
      )}
      <Button size="sm" onClick={onPick} disabled={readOnly}>
        <Film />
        Wählen
      </Button>
    </div>
  );
}

export function BrandingPanel() {
  const { project, update, readOnly, trust, post } = useEditor();
  const settings = useEngineSettings();
  const { toast, fail } = useToast();
  const [picking, setPicking] = useState<null | 'intro' | 'outro' | 'watermark'>(null);
  const wm = project.watermark;

  const onPick = (file: PickedFile) => {
    names.set(keyOf(file.source), file.name);
    if (picking === 'watermark') {
      update((p) => ({ ...p, watermark: { source: file.source, position: p.watermark?.position ?? 'bottom_right', opacity: p.watermark?.opacity ?? 0.8, size: p.watermark?.size ?? 0.15, margin: p.watermark?.margin ?? 0.03 } }));
    } else if (picking) {
      const ref: ClipRef = { source: file.source, in_ms: 0, out_ms: file.duration_ms ?? null };
      update((p) => ({ ...p, [picking]: ref }));
    }
  };

  const setWm = (patch: Partial<NonNullable<Project['watermark']>>, coalesce?: string) =>
    update((p) => (p.watermark ? { ...p, watermark: { ...p.watermark, ...patch } } : p), coalesce ? { coalesce } : undefined);

  const channels = post.targets.map((t) => t.channel);
  const saveDefaults = async (channelId: string) => {
    if (!settings.data) return;
    const raw: ChannelDefaults = { intro: project.intro ?? null, outro: project.outro ?? null, watermark: project.watermark ?? null, loudness_lufs: project.audio_fx?.loudness_lufs ?? -14 };
    // Defaults may only reference library files or files picked on this computer – never a local path that
    // arrived with a shared project.
    const { defaults: d, dropped } = sanitizeDefaults(raw, settings.data.picked_files);
    try {
      await settings.save({ channel_defaults: { ...settings.data.channel_defaults, [channelId]: d } });
      toast({
        tone: 'success',
        title: 'Als Standard gespeichert',
        description: dropped
          ? 'Dateien, die nicht aus der Bibliothek stammen und hier nicht ausgewählt wurden, wurden nicht übernommen – bitte neu wählen.'
          : 'Neue Projekte für diesen Kanal bekommen Intro, Outro, Logo und Lautstärke automatisch.',
      });
    } catch (err) {
      fail('Standard konnte nicht gespeichert werden', err);
    }
  };

  return (
    <>
      <PanelSection title="Intro & Outro">
        <RefRow label="Intro" value={project.intro} readOnly={readOnly} onPick={() => setPicking('intro')} onClear={() => update((p) => ({ ...p, intro: null }))} />
        <RefRow label="Outro" value={project.outro} readOnly={readOnly} onPick={() => setPicking('outro')} onClear={() => update((p) => ({ ...p, outro: null }))} />
        {(project.intro?.out_ms || project.outro?.out_ms) && (
          <Hint>
            Verlängert das Video um {formatDuration((project.intro?.out_ms ?? 0) + (project.outro?.out_ms ?? 0))}. Intro und Outro bekommen keine Musik, Untertitel oder
            Logo.
          </Hint>
        )}
      </PanelSection>
      <PanelSection
        title="Logo / Wasserzeichen"
        actions={
          wm && (
            <Button size="icon-sm" variant="ghost" aria-label="Logo entfernen" onClick={() => update((p) => ({ ...p, watermark: null }))} disabled={readOnly}>
              <X />
            </Button>
          )
        }
      >
        {wm ? (
          <>
            <span className="truncate text-xs" title={nameOf(wm.source)}>
              {nameOf(wm.source)}
            </span>
            <Select value={wm.position ?? 'bottom_right'} onChange={(v) => setWm({ position: v })} options={CORNERS} disabled={readOnly} aria-label="Position" />
            <SliderRow label="Größe" value={wm.size ?? 0.15} min={0.03} max={0.5} step={0.01} format={formatPercent} disabled={readOnly} onChange={(v) => setWm({ size: v }, 'wm-size')} />
            <SliderRow label="Deckkraft" value={wm.opacity ?? 0.8} min={0.1} max={1} step={0.05} format={formatPercent} disabled={readOnly} onChange={(v) => setWm({ opacity: v }, 'wm-opacity')} />
            <SliderRow label="Abstand zum Rand" value={wm.margin ?? 0.03} min={0} max={0.15} step={0.005} format={formatPercent} disabled={readOnly} onChange={(v) => setWm({ margin: v }, 'wm-margin')} />
          </>
        ) : (
          <Button size="sm" onClick={() => setPicking('watermark')} disabled={readOnly} className="self-start">
            <ImagePlus />
            Logo wählen
          </Button>
        )}
      </PanelSection>
      {channels.length > 0 && (
        <PanelSection title="Standard für Kanäle">
          <Hint>Intro, Outro, Logo und Lautstärke dieses Projekts für neue Projekte eines Kanals übernehmen.</Hint>
          {channels.map((c) => {
            const has = !!channelDefaults(settings.data, c.id);
            return (
              <div key={c.id} className="flex items-center gap-2 text-xs">
                <ChannelLabel channel={c} className="min-w-0 flex-1" />
                {has && <span className="text-micro text-muted">hat Standard</span>}
                <Button size="sm" onClick={() => void saveDefaults(c.id)} disabled={!settings.data}>
                  <Star />
                  Als Standard
                </Button>
              </div>
            );
          })}
        </PanelSection>
      )}
      <AssetPicker
        open={picking !== null}
        onOpenChange={(o) => !o && setPicking(null)}
        kind={picking === 'watermark' ? 'image' : 'video'}
        title={picking === 'watermark' ? 'Logo wählen' : picking === 'intro' ? 'Intro wählen' : 'Outro wählen'}
        trust={trust}
        onPick={onPick}
      />
    </>
  );
}
