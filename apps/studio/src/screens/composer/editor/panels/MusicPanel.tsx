import { Button } from '@fanout/ui/components/button';
import { useToast } from '@fanout/ui/components/toast';
import { ArrowRightToLine, Music, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { SwitchField } from '../../../../components/ui';
import { timelineMs, type AudioTrack } from '../../../../lib/project';
import { AssetPicker, type PickedFile } from '../AssetPicker';
import { useEditor } from '../EditorContext';
import { clampToTimeline, newId } from '../ops';
import { Hint, PanelSection, SliderRow, formatDb, formatSeconds } from './common';

const names = new Map<string, string>();

export function MusicPanel() {
  const ed = useEditor();
  const { project, update, readOnly, trust, clock, selection, select } = ed;
  const { toast } = useToast();
  const [picking, setPicking] = useState(false);
  const total = timelineMs(project);
  const tracks = project.audio ?? [];

  const add = (file: PickedFile) => {
    const start = Math.min(clock.get(), Math.max(0, total - 1000));
    const available = total - start;
    const len = file.duration_ms ? Math.min(file.duration_ms, available) : available;
    if (len < 500) {
      toast({ tone: 'error', title: 'Zu wenig Platz', description: 'Den Abspielpunkt weiter nach vorn setzen.' });
      return;
    }
    const id = newId('aud');
    names.set(id, file.name);
    const track: AudioTrack = {
      id,
      source: file.source,
      role: 'music',
      start_ms: Math.round(start),
      in_ms: 0,
      out_ms: Math.round(len),
      gain_db: -12,
      duck: true,
      fade_in_ms: Math.min(1000, Math.floor(len / 4)),
      fade_out_ms: Math.min(2000, Math.floor(len / 4)),
    };
    update((p) => clampToTimeline({ ...p, audio: [...(p.audio ?? []), track] }));
    select({ kind: 'audio', id });
  };

  const patch = (id: string, change: Partial<AudioTrack>, coalesce?: string) =>
    update((p) => clampToTimeline({ ...p, audio: (p.audio ?? []).map((a) => (a.id === id ? { ...a, ...change } : a)) }), coalesce ? { coalesce: `${coalesce}-${id}` } : undefined);

  return (
    <>
      <PanelSection
        title="Musik"
        actions={
          <Button size="sm" onClick={() => setPicking(true)} disabled={readOnly}>
            <Plus />
            Hinzufügen
          </Button>
        }
      >
        {tracks.length === 0 && <Hint>Musik wird am Abspielpunkt eingefügt. Mit Ducking wird sie automatisch leiser, sobald im Video gesprochen wird.</Hint>}
      </PanelSection>
      {tracks.map((a, i) => {
        const len = a.out_ms - (a.in_ms ?? 0);
        const selected = selection?.kind === 'audio' && selection.id === a.id;
        return (
          <PanelSection
            key={a.id}
            title={names.get(a.id ?? '') ?? `Musik ${i + 1}`}
            className={selected ? 'bg-accent-soft' : undefined}
            actions={
              <>
                <Button size="icon-sm" variant="ghost" aria-label="An den Abspielpunkt setzen" title="An den Abspielpunkt setzen" disabled={readOnly} onClick={() => patch(a.id!, { start_ms: Math.round(clock.get()) })}>
                  <ArrowRightToLine />
                </Button>
                <Button size="icon-sm" variant="danger" aria-label="Musik entfernen" disabled={readOnly} onClick={() => update((p) => ({ ...p, audio: (p.audio ?? []).filter((x) => x.id !== a.id) }))}>
                  <Trash2 />
                </Button>
              </>
            }
          >
            <span className="flex items-center gap-1.5 text-micro text-muted">
              <Music className="size-3" aria-hidden="true" />
              ab {formatSeconds(a.start_ms)} · {formatSeconds(len)} lang
            </span>
            <SliderRow label="Lautstärke" value={a.gain_db ?? 0} min={-30} max={6} step={0.5} format={formatDb} disabled={readOnly} onChange={(v) => patch(a.id!, { gain_db: v }, 'gain')} />
            <SliderRow
              label="Einblenden"
              value={a.fade_in_ms ?? 0}
              min={0}
              max={Math.max(0, Math.min(10_000, len - (a.fade_out_ms ?? 0)))}
              step={100}
              format={formatSeconds}
              disabled={readOnly}
              onChange={(v) => patch(a.id!, { fade_in_ms: Math.round(v) }, 'fadein')}
            />
            <SliderRow
              label="Ausblenden"
              value={a.fade_out_ms ?? 0}
              min={0}
              max={Math.max(0, Math.min(10_000, len - (a.fade_in_ms ?? 0)))}
              step={100}
              format={formatSeconds}
              disabled={readOnly}
              onChange={(v) => patch(a.id!, { fade_out_ms: Math.round(v) }, 'fadeout')}
            />
            <SwitchField label="Bei Sprache leiser (Ducking)" checked={!!a.duck} onChange={(duck) => patch(a.id!, { duck })} disabled={readOnly} />
          </PanelSection>
        );
      })}
      <AssetPicker open={picking} onOpenChange={setPicking} kind="audio" title="Musik wählen" trust={trust} onPick={add} />
    </>
  );
}
