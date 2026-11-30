import { Button } from '@fanout/ui/components/button';
import { Select } from '@fanout/ui/components/select';
import { Combine, Scissors, Trash2 } from 'lucide-react';
import { formatTimecode } from '../../../../lib/format';
import { MAX_SPEED, MIN_SPEED } from '../../../../lib/project';
import { useEditor } from '../EditorContext';
import { clipSpans, deleteClip, joinClips, setClipSpeed, splitAt } from '../ops';
import { Hint, PanelSection, SliderRow, formatPercent, formatSeconds } from './common';

const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2].filter((s) => s >= MIN_SPEED && s <= MAX_SPEED);

export function ClipPanel() {
  const ed = useEditor();
  const { project, update, selection, readOnly, clock } = ed;
  const spans = clipSpans(project);
  const index = selection?.kind === 'clip' ? selection.index : null;
  const span = index !== null ? spans[index] : undefined;

  const split = () => {
    const next = splitAt(project, clock.get());
    if (next) update(() => next);
  };

  if (!span) {
    return (
      <PanelSection title="Schnitt">
        <Hint>Einen Clip in der Zeitleiste anklicken, um ihn zu bearbeiten.</Hint>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={split} disabled={readOnly} title="Taste S">
            <Scissors />
            Am Abspielpunkt teilen
          </Button>
        </div>
        <Hint>
          {spans.length} {spans.length === 1 ? 'Clip' : 'Clips'} · Ränder ziehen zum Kürzen, Clips ziehen zum Umsortieren. Tasten: Leertaste abspielen, J/K/L
          spulen, ←/→ ein Bild, S teilen, Entf löschen, Strg+Z rückgängig.
        </Hint>
      </PanelSection>
    );
  }

  const clip = span.clip;
  const canJoin = !!joinClips(project, span.index);
  const transition = clip.transition_in?.kind === 'crossfade' ? 'crossfade' : 'cut';
  const maxFade = Math.min(2000, span.end - span.start, span.index > 0 ? (spans[span.index - 1]!.end - spans[span.index - 1]!.start) : 0);

  return (
    <>
      <PanelSection
        title={`Clip ${span.index + 1}`}
        actions={
          <>
            <Button size="icon-sm" variant="ghost" aria-label="Am Abspielpunkt teilen" title="Teilen (S)" onClick={split} disabled={readOnly}>
              <Scissors />
            </Button>
            <Button size="icon-sm" variant="ghost" aria-label="Mit nächstem Clip verbinden" title="Mit nächstem Clip verbinden" disabled={readOnly || !canJoin} onClick={() => update((p) => joinClips(p, span.index) ?? p)}>
              <Combine />
            </Button>
            <Button
              size="icon-sm"
              variant="danger"
              aria-label="Clip löschen"
              title="Löschen (Entf)"
              disabled={readOnly || spans.length <= 1}
              onClick={() => {
                update((p) => deleteClip(p, span.index));
                ed.select(null);
              }}
            >
              <Trash2 />
            </Button>
          </>
        }
      >
        <div className="grid grid-cols-3 gap-2 text-xs">
          <span className="flex flex-col">
            <span className="text-muted">Im Video ab</span>
            <span className="font-mono">{formatTimecode(span.start)}</span>
          </span>
          <span className="flex flex-col">
            <span className="text-muted">Länge</span>
            <span className="font-mono">{formatSeconds(span.end - span.start)}</span>
          </span>
          <span className="flex flex-col">
            <span className="text-muted">Aus der Datei</span>
            <span className="font-mono" title="Anfang – Ende in der Originaldatei">
              {formatTimecode(clip.in_ms)}–{formatTimecode(clip.out_ms)}
            </span>
          </span>
        </div>
      </PanelSection>
      <PanelSection title="Tempo & Ton">
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="text-muted">Geschwindigkeit</span>
          <Select
            className="w-28"
            value={String(clip.speed ?? 1)}
            onChange={(v) => update((p) => setClipSpeed(p, span.index, Number(v)))}
            options={SPEEDS.map((s) => ({ value: String(s), label: `${s.toLocaleString('de-DE')}×` }))}
            disabled={readOnly}
            aria-label="Geschwindigkeit"
          />
        </div>
        <SliderRow
          label="Lautstärke des Clips"
          value={clip.volume ?? 1}
          min={0}
          max={2}
          step={0.05}
          format={formatPercent}
          disabled={readOnly}
          onChange={(v) => update((p) => ({ ...p, video: (p.video ?? []).map((c, i) => (i === span.index ? { ...c, volume: v } : c)) }), { coalesce: `vol-${clip.id}` })}
        />
      </PanelSection>
      {span.index > 0 && (
        <PanelSection title="Übergang vom vorherigen Clip">
          <Select
            value={transition}
            onChange={(v) =>
              update((p) => ({
                ...p,
                video: (p.video ?? []).map((c, i) => (i === span.index ? { ...c, transition_in: v === 'crossfade' ? { kind: 'crossfade', duration_ms: Math.min(500, maxFade) } : null } : c)),
              }))
            }
            options={[
              { value: 'cut', label: 'Harter Schnitt' },
              { value: 'crossfade', label: 'Überblenden' },
            ]}
            disabled={readOnly}
            aria-label="Übergang"
          />
          {transition === 'crossfade' && maxFade > 100 && (
            <SliderRow
              label="Dauer"
              value={clip.transition_in?.duration_ms ?? 500}
              min={100}
              max={maxFade}
              step={50}
              format={formatSeconds}
              disabled={readOnly}
              onChange={(v) =>
                update((p) => ({ ...p, video: (p.video ?? []).map((c, i) => (i === span.index ? { ...c, transition_in: { kind: 'crossfade', duration_ms: Math.round(v) } } : c)) }), {
                  coalesce: `fade-${clip.id}`,
                })
              }
            />
          )}
        </PanelSection>
      )}
    </>
  );
}
