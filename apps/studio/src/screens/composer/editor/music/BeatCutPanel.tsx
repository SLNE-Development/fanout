/**
 * "Schnitt im Takt": re-times the clips so every cut lands on the beat of a music track – generated music
 * (exact grid) or music from the library (beat analysis). One undo step; "Ansehen" plays it from the start.
 */
import { Button } from '@fanout/ui/components/button';
import { Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { RadioGroup } from '@fanout/ui/components/radio-group';
import { Select } from '@fanout/ui/components/select';
import { useToast } from '@fanout/ui/components/toast';
import { Play, Scissors, Undo2 } from 'lucide-react';
import { useState } from 'react';
import { timelineMs, type AudioTrack } from '../../../../lib/project';
import { useEditor } from '../EditorContext';
import { clampToTimeline } from '../ops';
import { Hint, PanelSection } from '../panels/common';
import { beatCut, type CutUnit } from './beatSync';
import { gridOfTrack, songFor } from './shared';
import { fileName } from '../../../../lib/media';

const UNIT_OPTIONS: { value: CutUnit; label: string }[] = [
  { value: 'beat', label: 'Jeder Beat' },
  { value: 'two_beats', label: 'Alle 2 Beats' },
  { value: 'bar', label: 'Jeder Takt' },
  { value: 'energy', label: 'Nach Energie' },
];

export function trackLabel(a: AudioTrack, i: number): string {
  const song = songFor(a);
  if (song) return song.title;
  if (a.source.kind === 'path') return fileName(a.source.path);
  return `Musik ${i + 1}`;
}

export function BeatCutPanel() {
  const ed = useEditor();
  const { project, update, readOnly, analysisFor, sourceDuration, store } = ed;
  const { toast } = useToast();
  const music = (project.audio ?? []).filter((a) => (a.role ?? 'music') === 'music');
  const [trackId, setTrackId] = useState<string | null>(music[0]?.id ?? null);
  const [unit, setUnit] = useState<CutUnit>('two_beats');
  const [order, setOrder] = useState<'keep' | 'energy'>('keep');
  const [fitEnd, setFitEnd] = useState(true);
  const [applied, setApplied] = useState(false);
  const track = music.find((a) => a.id === trackId) ?? music[0];
  const info = track ? gridOfTrack(track, analysisFor(track.source)) : null;
  const clips = project.video ?? [];

  const run = () => {
    if (!track || !info) return;
    const facts = clips.map((c) => {
      const a = analysisFor(c.source);
      const energy = a?.energy?.normalized.length ? a.energy.normalized.reduce((s, v) => s + v, 0) / a.energy.normalized.length : undefined;
      return { sourceDuration: sourceDuration(c.source), moments: a?.moments ?? [], energy };
    });
    const musicEnd = track.start_ms + (track.out_ms - (track.in_ms ?? 0));
    const result = beatCut(clips, facts, info.grid, { unit, order, endMs: fitEnd ? musicEnd : null });
    update((p) => clampToTimeline({ ...p, video: result.clips }));
    setApplied(true);
    ed.seek(0);
    toast({
      tone: 'success',
      title: 'Im Takt geschnitten',
      description: `${result.snapped} Schnitte liegen jetzt auf dem Beat${result.dropped ? `, ${result.dropped} Clips passten nicht mehr hinein` : ''}.`,
    });
  };

  if (!music.length) {
    return (
      <PanelSection title="Schnitt im Takt">
        <Hint>Zuerst Musik hinzufügen – unter „Musik erzeugen“ oder „Musik“. Danach lassen sich die Schnitte auf ihre Beats legen.</Hint>
      </PanelSection>
    );
  }

  return (
    <PanelSection title="Schnitt im Takt">
      <Hint>Die Clips werden so gekürzt oder verlängert, dass jeder Schnitt auf einem Beat der Musik liegt.</Hint>
      {music.length > 1 && (
        <Select value={track?.id ?? null} onChange={setTrackId} options={music.map((a, i) => ({ value: a.id!, label: trackLabel(a, i) }))} aria-label="Musik" disabled={readOnly} />
      )}
      {!info && <Notice tone="warning">Die Beats dieser Musik werden noch erkannt – oder sie hat keinen klaren Takt.</Notice>}
      {info && !info.generated && info.confidence < 0.3 && <Notice tone="warning">Der Takt dieser Musik ist nicht eindeutig. Das Ergebnis kann ungenau sein.</Notice>}
      <Segmented name="beat-unit" label="Schnitt-Abstand" value={unit} onChange={setUnit} options={UNIT_OPTIONS} className="flex-wrap" />
      {unit === 'energy' && <Hint>Schnelle Schnitte im Höhepunkt, ruhige am Anfang und Ende. Jeder Clip beginnt mit seinem stärksten Moment.</Hint>}
      <RadioGroup
        value={order}
        onChange={setOrder}
        aria-label="Reihenfolge"
        options={[
          { value: 'keep', label: 'Reihenfolge behalten' },
          { value: 'energy', label: 'Nach Energie ordnen', description: 'Die stärksten Clips kommen in den Höhepunkt der Musik.' },
        ]}
      />
      <Segmented
        name="beat-end"
        label="Ende"
        value={fitEnd ? 'fit' : 'free'}
        onChange={(v) => setFitEnd(v === 'fit')}
        options={[
          { value: 'fit', label: 'Endet mit der Musik' },
          { value: 'free', label: 'Alle Clips behalten' },
        ]}
      />
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="primary" disabled={readOnly || !info || clips.length === 0} onClick={run}>
          <Scissors />
          Im Takt schneiden
        </Button>
        {applied && (
          <>
            <Button size="sm" onClick={() => { ed.seek(0); ed.play(); }}>
              <Play />
              Ansehen
            </Button>
            <Button size="sm" variant="ghost" disabled={!store.canUndo} onClick={() => { store.undo(); setApplied(false); }}>
              <Undo2 />
              Rückgängig
            </Button>
          </>
        )}
      </div>
      <Hint>Gesamtlänge jetzt: {Math.round(timelineMs(project) / 100) / 10} s</Hint>
    </PanelSection>
  );
}
