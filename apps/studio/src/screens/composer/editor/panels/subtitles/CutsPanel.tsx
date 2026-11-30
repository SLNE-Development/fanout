/**
 * Side panel "Pausen": finds pauses and filler words, shows them as markers on the timeline and in a list,
 * and cuts accepted ones out with a ripple (subtitles, markers, overlays and music move along). Every cut is
 * one undo step.
 */
import { Button } from '@fanout/ui/components/button';
import { cn } from '@fanout/ui/cn';
import { Switch } from '@fanout/ui/components/switch';
import { useToast } from '@fanout/ui/components/toast';
import { AudioLines, Check, Play, ScissorsLineDashed, Search, X } from 'lucide-react';
import { useState } from 'react';
import { transcribe } from '../../../../../lib/engine';
import { formatTimecode } from '../../../../../lib/format';
import type { Marker, Project } from '../../../../../lib/project';
import { addMarkers, MARKER_COLOR } from '../../markers';
import { formatSeconds, Hint, PanelSection, SliderRow } from '../common';
import { cuesToTranscript } from '../../subtitles';
import { cutLength, cutRanges } from './rippleCut';
import { playRange } from './state';
import { CUT_ORIGIN, cutMarkers, isCutMarker, markerRange, pauseLength } from './suggestions';
import { silencesOnTimeline } from './timeMap';
import { useSubtitles } from './useSubtitles';

/** Cuts the given markers' ranges out of the project in one step. */
function applyCuts(p: Project, ids: Set<string>): Project {
  const ranges = (p.markers ?? []).filter((m) => m.id && ids.has(m.id)).map(markerRange);
  const cut = cutRanges(p, ranges);
  // Markers inside a cut are gone already; drop leftovers of the applied ones (e.g. clamped edges).
  return { ...cut, markers: (cut.markers ?? []).filter((m) => !(m.id && ids.has(m.id))) };
}

export function CutsPanel() {
  const { ed, cues } = useSubtitles();
  const { project, readOnly, update } = ed;
  const { toast, fail } = useToast();
  const [threshold, setThreshold] = useState(700);
  const [fillers, setFillers] = useState(true);
  const [soft, setSoft] = useState(false);
  const [silence, setSilence] = useState(true);
  const [busy, setBusy] = useState(false);

  const all = (project.markers ?? []).filter(isCutMarker);
  const pending = all.filter((m) => (m.status ?? 'pending') === 'pending');
  const accepted = all.filter((m) => m.status === 'accepted');
  const analysed = (project.video ?? []).some((c) => ed.analysisFor(c.source));

  const search = async () => {
    setBusy(true);
    try {
      const fromTranscript = cues.length
        ? await transcribe.cutSuggestions(cuesToTranscript(cues), { fillers, soft_fillers: fillers && soft, pauses: true, pause_threshold_ms: threshold })
        : [];
      const silences = silence ? silencesOnTimeline(project, (s) => ed.analysisFor(s)?.silences ?? null) : [];
      const found = cutMarkers(fromTranscript, silences, threshold);
      // Earlier open suggestions are replaced (one undo step).
      update((p) => {
        const kept = (p.markers ?? []).filter((m) => !(m.origin === CUT_ORIGIN && (m.status ?? 'pending') === 'pending'));
        return addMarkers({ ...p, markers: kept }, found, { origin: CUT_ORIGIN });
      });
      toast({ tone: found.length ? 'success' : 'info', title: found.length ? `${found.length} Stellen gefunden` : 'Keine Pausen oder Füllwörter gefunden' });
    } catch (err) {
      fail('Suche fehlgeschlagen', err);
    } finally {
      setBusy(false);
    }
  };

  const cut = (list: Marker[], title: string) => {
    if (!list.length) return;
    const ids = new Set(list.map((m) => m.id!).filter(Boolean));
    const saved = cutLength(list.map(markerRange));
    update((p) => applyCuts(p, ids));
    toast({ tone: 'success', title, description: `Das Video ist ${formatSeconds(saved)} kürzer. „Rückgängig“ holt alles zurück.` });
  };

  const longPauses = pending.filter((m) => m.kind === 'silence' && pauseLength(m) >= threshold);
  const sureFillers = pending.filter((m) => m.kind === 'filler' && (m.score ?? 1) >= 1);

  return (
    <>
      <PanelSection title="Pausen & Füllwörter">
        <Hint>
          Findet lange Pausen und „ähm“, „äh“ und Co. Ausgeschnitten wird erst, wenn du übernimmst.
          {!cues.length && ' Für Füllwörter braucht es zuerst Untertitel (Spracherkennung).'}
        </Hint>
        <SliderRow label="Pausen ab" value={threshold} min={300} max={2000} step={50} format={formatSeconds} onChange={setThreshold} disabled={readOnly} />
        <div className="flex flex-col gap-1.5 text-xs">
          <label className="flex items-center gap-2">
            <Switch checked={fillers} onCheckedChange={setFillers} disabled={readOnly || !cues.length} />
            Füllwörter (ähm, äh …)
          </label>
          <label className={cn('flex items-center gap-2', !fillers && 'opacity-60')}>
            <Switch checked={soft} onCheckedChange={setSoft} disabled={readOnly || !cues.length || !fillers} />
            Auch „also“, „halt“, „quasi“ (unsicher)
          </label>
          <label className="flex items-center gap-2">
            <Switch checked={silence} onCheckedChange={setSilence} disabled={readOnly} />
            Stille aus der Tonspur
            {!analysed && <span className="text-micro text-muted">(Analyse läuft)</span>}
          </label>
        </div>
        <Button size="sm" variant="primary" className="self-start" onClick={() => void search()} disabled={readOnly || busy || (!cues.length && !silence)}>
          <Search />
          Vorschläge suchen
        </Button>
      </PanelSection>

      {(pending.length > 0 || accepted.length > 0) && (
        <PanelSection title={`Vorschläge (${pending.length})`}>
          <div className="flex flex-wrap gap-1.5">
            <Button size="sm" onClick={() => cut(longPauses, `${longPauses.length} Pausen entfernt`)} disabled={readOnly || !longPauses.length}>
              <AudioLines />
              Alle Pausen über {formatSeconds(threshold)} entfernen
            </Button>
            <Button size="sm" onClick={() => cut(sureFillers, `${sureFillers.length} Füllwörter entfernt`)} disabled={readOnly || !sureFillers.length}>
              <ScissorsLineDashed />
              Alle Füllwörter entfernen
            </Button>
            <Button size="sm" variant="ghost" onClick={() => update((p) => ({ ...p, markers: (p.markers ?? []).map((m) => (isCutMarker(m) && (m.status ?? 'pending') === 'pending' ? { ...m, status: 'rejected' as const } : m)) }))} disabled={readOnly || !pending.length}>
              Alle verwerfen
            </Button>
          </div>
          {accepted.length > 0 && (
            <Button size="sm" variant="primary" className="self-start" onClick={() => cut(accepted, `${accepted.length} Stellen ausgeschnitten`)} disabled={readOnly}>
              <ScissorsLineDashed />
              Übernommene ausschneiden ({accepted.length})
            </Button>
          )}
          <Hint>Zusammen {formatSeconds(cutLength(pending.map(markerRange)))} – an der Zeitleiste rot (Füllwort) und grau (Pause) markiert.</Hint>
          <ul className="-mx-1.5 flex max-h-[360px] flex-col overflow-y-auto">
            {pending.map((m) => (
              <li key={m.id} className="flex items-center gap-1.5 rounded-sm px-1.5 py-1 text-xs hover:bg-surface-raised">
                <span className="size-2.5 shrink-0 rounded-[2px]" style={{ background: MARKER_COLOR[m.kind] }} aria-hidden="true" />
                <button
                  type="button"
                  className="min-w-0 flex-1 cursor-pointer truncate border-0 bg-transparent p-0 text-left text-text"
                  onClick={() => {
                    ed.select({ kind: 'marker', id: m.id! });
                    ed.seek(m.at_ms);
                  }}
                >
                  <span className="font-mono text-muted">{formatTimecode(m.at_ms)}</span>{' '}
                  {m.kind === 'filler' ? `„${m.label}“${(m.score ?? 1) < 1 ? ' (unsicher)' : ''}` : `${m.label ?? 'Pause'} ${formatSeconds(pauseLength(m))}`}
                </button>
                <Button size="icon-sm" variant="ghost" aria-label="Anhören" title="Stelle mit etwas Vorlauf anhören" onClick={() => playRange(ed, m.at_ms - 1500, m.at_ms + (m.duration_ms ?? 0) + 1000)}>
                  <Play />
                </Button>
                <Button size="icon-sm" variant="ghost" aria-label="Ausschneiden" title="Ausschneiden" disabled={readOnly} onClick={() => cut([m], m.kind === 'filler' ? `„${m.label}“ entfernt` : 'Pause entfernt')}>
                  <Check />
                </Button>
                <Button size="icon-sm" variant="ghost" aria-label="Verwerfen" title="Verwerfen" disabled={readOnly} onClick={() => ed.markers.setStatus(m.id!, 'rejected')}>
                  <X />
                </Button>
              </li>
            ))}
          </ul>
        </PanelSection>
      )}
    </>
  );
}
