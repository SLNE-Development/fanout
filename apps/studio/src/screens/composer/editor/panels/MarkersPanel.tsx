import { Button } from '@fanout/ui/components/button';
import { cn } from '@fanout/ui/cn';
import { useToast } from '@fanout/ui/components/toast';
import { AudioWaveform, Check, Drum, Trash2, X } from 'lucide-react';
import { formatTimecode } from '../../../../lib/format';
import type { MarkerKind } from '../../../../lib/project';
import { useEditor } from '../EditorContext';
import { MARKER_COLOR, MARKER_LABEL, removeMarkers, type MarkerInput } from '../markers';
import { clipSpans, timelineTimeOf } from '../ops';
import { Hint, PanelSection } from './common';

export function MarkersPanel() {
  const ed = useEditor();
  const { project, readOnly, markers, analysisFor, selection, select, update } = ed;
  const { toast } = useToast();
  const list = project.markers ?? [];
  const spans = clipSpans(project);
  const analysed = spans.some((s) => analysisFor(s.clip.source));

  /** Analysis results of every clip, mapped from source to timeline times. */
  const fromAnalysis = (kind: MarkerKind): MarkerInput[] => {
    const out: MarkerInput[] = [];
    for (const s of spans) {
      const a = analysisFor(s.clip.source);
      if (!a) continue;
      if (kind === 'beat') {
        const downbeats = new Set(a.beats?.downbeats_ms ?? []);
        for (const b of a.beats?.beats_ms ?? []) {
          const t = timelineTimeOf(s, b);
          if (t !== null) out.push({ at_ms: t, kind: 'beat', label: downbeats.has(b) ? 'Taktanfang' : null, score: a.beats?.confidence ?? null });
        }
      } else if (kind === 'silence') {
        for (const iv of a.silences) {
          const start = timelineTimeOf(s, Math.max(iv.start_ms, s.clip.in_ms));
          const end = timelineTimeOf(s, Math.min(iv.end_ms, s.clip.out_ms));
          if (start !== null && end !== null && end - start >= 300) out.push({ at_ms: start, kind: 'silence', duration_ms: Math.round(end - start), label: 'Stille' });
        }
      } else if (kind === 'highlight') {
        for (const m of a.moments) {
          const start = timelineTimeOf(s, Math.max(m.start_ms, s.clip.in_ms));
          const end = timelineTimeOf(s, Math.min(m.end_ms, s.clip.out_ms));
          if (start !== null && end !== null && end > start) out.push({ at_ms: start, kind: 'highlight', duration_ms: Math.round(end - start), score: m.score });
        }
      }
    }
    return out;
  };

  const suggest = (kind: MarkerKind) => {
    const found = fromAnalysis(kind);
    markers.add(found, { origin: 'analysis', replace: true });
    toast({ tone: found.length ? 'success' : 'info', title: found.length ? `${found.length} ${MARKER_LABEL[kind]}-Marker gesetzt` : 'Nichts gefunden' });
  };

  return (
    <>
      <PanelSection title="Vorschläge aus der Analyse">
        {!analysed && <Hint>Das Video wird gerade analysiert – danach lassen sich Beats, Pausen und Highlights markieren.</Hint>}
        <div className="flex flex-wrap gap-1.5">
          <Button size="sm" onClick={() => suggest('beat')} disabled={readOnly || !analysed}>
            <Drum />
            Beats
          </Button>
          <Button size="sm" onClick={() => suggest('silence')} disabled={readOnly || !analysed}>
            <AudioWaveform />
            Pausen
          </Button>
          <Button size="sm" onClick={() => suggest('highlight')} disabled={readOnly || !analysed}>
            Highlights
          </Button>
        </div>
      </PanelSection>
      <PanelSection
        title={`Marker (${list.length})`}
        actions={
          list.some((m) => m.status === 'rejected') && (
            <Button size="sm" variant="ghost" onClick={() => update((p) => removeMarkers(p, (m) => m.status === 'rejected'))} disabled={readOnly}>
              Verworfene entfernen
            </Button>
          )
        }
      >
        {list.length === 0 ? (
          <Hint>Noch keine Marker.</Hint>
        ) : (
          <ul className="flex max-h-[320px] flex-col overflow-y-auto">
            {list.map((m) => {
              const status = m.status ?? 'pending';
              const active = selection?.kind === 'marker' && selection.id === m.id;
              return (
                <li key={m.id} className={cn('flex items-center gap-2 rounded-sm px-1.5 py-1 text-xs', active && 'bg-surface-raised', status === 'rejected' && 'opacity-50')}>
                  <span className="size-2.5 shrink-0 rounded-[2px]" style={{ background: MARKER_COLOR[m.kind] }} aria-hidden="true" />
                  <button
                    type="button"
                    className="min-w-0 flex-1 cursor-pointer truncate border-0 bg-transparent p-0 text-left text-text"
                    onClick={() => {
                      select({ kind: 'marker', id: m.id! });
                      ed.seek(m.at_ms);
                    }}
                  >
                    <span className="font-mono text-muted">{formatTimecode(m.at_ms)}</span> {MARKER_LABEL[m.kind]}
                    {m.label ? ` · ${m.label}` : ''}
                  </button>
                  {status === 'accepted' && <span className="text-micro text-success">übernommen</span>}
                  {!readOnly && status !== 'accepted' && (
                    <Button size="icon-sm" variant="ghost" aria-label="Übernehmen" title="Übernehmen" onClick={() => markers.setStatus(m.id!, 'accepted')}>
                      <Check />
                    </Button>
                  )}
                  {!readOnly && status !== 'rejected' && (
                    <Button size="icon-sm" variant="ghost" aria-label="Verwerfen" title="Verwerfen" onClick={() => markers.setStatus(m.id!, 'rejected')}>
                      <X />
                    </Button>
                  )}
                  {!readOnly && (
                    <Button size="icon-sm" variant="ghost" aria-label="Löschen" title="Löschen" onClick={() => markers.remove(m.id!)}>
                      <Trash2 />
                    </Button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </PanelSection>
    </>
  );
}
