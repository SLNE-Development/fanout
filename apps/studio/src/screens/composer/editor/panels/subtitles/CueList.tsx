/**
 * The cue editor: search & replace, text helpers, shifting, and the list of cues with text, timing, word
 * timings, play, split, merge and delete.
 */
import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { Input, Textarea } from '@fanout/ui/components/input';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { CaseUpper, ChevronDown, ChevronRight, Merge, Play, Replace, Split, Trash2, TriangleAlert, Wand } from 'lucide-react';
import { memo, useEffect, useMemo, useRef, useState } from 'react';
import { formatTimecode } from '../../../../../lib/format';
import type { Cue } from '../../../../../lib/project';
import { Hint, PanelSection } from '../common';
import {
  capitalizeSentences,
  cueLineCount,
  cueWords,
  findCues,
  mergeWithNext,
  regroupCues,
  removeCue,
  replaceInCues,
  retimeCue,
  retimeWord,
  setCueText,
  shiftCues,
  splitCue,
  tidySpacing,
  updateCue,
  type CueLimits,
} from './cues';
import { cueSelection, playRange, useSelectedCue } from './state';
import { useActiveCue, useSubtitles } from './useSubtitles';

const toSec = (ms: number) => (ms / 1000).toFixed(2);
const fromSec = (v: string) => {
  const n = Number(v.replace(',', '.'));
  return Number.isFinite(n) ? Math.round(n * 1000) : null;
};

export function CueList() {
  const { ed, cues, limits, setCues } = useSubtitles();
  const { readOnly } = ed;
  const { toast } = useToast();
  const [find, setFind] = useState('');
  const [replace, setReplace] = useState('');
  const [wholeWord, setWholeWord] = useState(false);
  const [shift, setShift] = useState('0,5');
  const selected = useSelectedCue();
  const active = useActiveCue(ed.clock, cues);
  const matches = useMemo(() => new Set(findCues(cues, find.trim(), { wholeWord })), [cues, find, wholeWord]);
  const shown = find.trim() ? cues.map((c, i) => [c, i] as const).filter(([, i]) => matches.has(i)) : cues.map((c, i) => [c, i] as const);

  if (!cues.length) return null;

  const doReplace = () => {
    const { cues: next, count } = replaceInCues(cues, find.trim(), replace, { wholeWord });
    if (count) setCues(() => next);
    toast({ tone: count ? 'success' : 'info', title: count ? `${count}× ersetzt` : 'Nichts gefunden' });
  };

  const doShift = (sign: 1 | -1) => {
    const ms = fromSec(shift);
    if (!ms) return;
    const only = selected !== null ? new Set([selected]) : undefined;
    setCues((c) => shiftCues(c, sign * ms, only));
  };

  return (
    <PanelSection title={`Text (${cues.length})`}>
      <div className="flex flex-col gap-1.5">
        <div className="flex gap-1.5">
          <Input placeholder="Suchen" value={find} onChange={(e) => setFind(e.target.value)} aria-label="Suchen" className="min-w-0 flex-1" />
          <Input placeholder="Ersetzen durch" value={replace} onChange={(e) => setReplace(e.target.value)} aria-label="Ersetzen durch" className="min-w-0 flex-1" />
          <Button size="icon" aria-label="Alle ersetzen" title="Alle Treffer ersetzen" onClick={doReplace} disabled={readOnly || !find.trim()}>
            <Replace />
          </Button>
        </div>
        <div className="flex items-center gap-2 text-xs text-muted">
          <label className="flex items-center gap-1.5">
            <Checkbox checked={wholeWord} onCheckedChange={(v) => setWholeWord(!!v)} />
            Nur ganze Wörter
          </label>
          {find.trim() && <span className="ml-auto">{matches.size} Treffer</span>}
        </div>
      </div>
      <div className="flex flex-wrap gap-1.5">
        <Button size="sm" onClick={() => setCues(capitalizeSentences)} disabled={readOnly} title="Am Satzanfang groß schreiben">
          <CaseUpper />
          Satzanfänge groß
        </Button>
        <Button size="sm" onClick={() => setCues(tidySpacing)} disabled={readOnly} title="Leerzeichen vor Satzzeichen entfernen">
          <Wand />
          Leerzeichen
        </Button>
        <Button size="sm" onClick={() => setCues((c) => regroupCues(c, limits))} disabled={readOnly} title="Untertitel nach Zeilenlänge und Satzenden neu aufteilen">
          <Split />
          Neu aufteilen
        </Button>
      </div>
      <div className="flex items-center gap-1.5 text-xs">
        <span className="text-muted">{selected !== null ? 'Markierten Untertitel' : 'Alle Untertitel'} verschieben um</span>
        <Input value={shift} onChange={(e) => setShift(e.target.value)} className="w-14 text-right font-mono" aria-label="Sekunden" />
        <span className="text-muted">s</span>
        <Button size="sm" onClick={() => doShift(-1)} disabled={readOnly} title="Früher">
          früher
        </Button>
        <Button size="sm" onClick={() => doShift(1)} disabled={readOnly} title="Später">
          später
        </Button>
      </div>
      <ul className="-mx-1.5 flex max-h-[420px] flex-col overflow-y-auto">
        {shown.map(([c, i]) => (
          <CueRow
            key={`${i}-${c.start_ms}`}
            cue={c}
            index={i}
            isLast={i === cues.length - 1}
            selected={selected === i}
            playing={active === i}
            limits={limits}
            readOnly={readOnly}
            setCues={setCues}
            onPlay={() => playRange(ed, c.start_ms, c.end_ms)}
            onSeek={(ms) => ed.seek(ms)}
          />
        ))}
      </ul>
      {find.trim() && !shown.length && <Hint>Kein Untertitel enthält „{find.trim()}“.</Hint>}
    </PanelSection>
  );
}

const CueRow = memo(function CueRow({
  cue,
  index,
  isLast,
  selected,
  playing,
  limits,
  readOnly,
  setCues,
  onPlay,
  onSeek,
}: {
  cue: Cue;
  index: number;
  isLast: boolean;
  selected: boolean;
  playing: boolean;
  limits: CueLimits;
  readOnly: boolean;
  setCues: (fn: (c: Cue[]) => Cue[], coalesce?: string) => void;
  onPlay: () => void;
  onSeek: (ms: number) => void;
}) {
  const [text, setText] = useState(cue.text);
  const [open, setOpen] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => setText(cue.text), [cue.text]);
  useEffect(() => {
    if (selected) row.current?.scrollIntoView({ block: 'nearest' });
  }, [selected]);
  const fit = cueLineCount(cue, limits);
  const words = cueWords(cue);

  const commit = () => {
    if (text.trim() !== cue.text) setCues((c) => (text.trim() ? updateCue(c, index, (x) => setCueText(x, text)) : removeCue(c, index)));
  };

  const splitAtCaret = () => {
    const caret = area.current?.selectionStart ?? Math.floor(text.length / 2);
    const before = text.slice(0, caret).split(/\s+/).filter(Boolean).length;
    setCues((c) => {
      const updated = text.trim() !== cue.text ? updateCue(c, index, (x) => setCueText(x, text)) : c;
      return splitCue(updated, index, Math.max(1, Math.min(before, cueWords(updated[index]!).length - 1)));
    });
  };

  const setTime = (edge: 'start' | 'end', value: string) => {
    const ms = fromSec(value);
    if (ms === null) return;
    setCues((c) => retimeCue(c, index, edge === 'start' ? ms : cue.start_ms, edge === 'end' ? ms : cue.end_ms, 100));
  };

  return (
    <li
      ref={row}
      className={cn('flex flex-col gap-1 rounded-sm px-1.5 py-1.5', selected && 'bg-surface-raised', playing && !selected && 'bg-primary/10')}
      onFocusCapture={() => cueSelection.set(index)}
    >
      <div className="flex items-center gap-1 text-micro">
        <Button size="icon-sm" variant="ghost" aria-label="Anhören" title="Diesen Untertitel abspielen" onClick={onPlay}>
          <Play />
        </Button>
        <TimeInput label="Anfang" value={cue.start_ms} onCommit={(v) => setTime('start', v)} readOnly={readOnly} />
        <span className="text-muted">–</span>
        <TimeInput label="Ende" value={cue.end_ms} onCommit={(v) => setTime('end', v)} readOnly={readOnly} />
        {(fit.cues > 1 || fit.overLong) && (
          <span className="flex items-center gap-1 text-warning" title={`Länger als ${limits.maxLines} Zeile(n) à ${limits.maxChars} Zeichen – wird im Video auf ${fit.cues} Einblendungen aufgeteilt`}>
            <TriangleAlert className="size-3" aria-hidden="true" />
            zu lang
          </span>
        )}
        <div className="ml-auto flex items-center">
          <Button size="icon-sm" variant="ghost" aria-label="Am Cursor teilen" title="Am Cursor teilen" onClick={splitAtCaret} disabled={readOnly || words.length < 2}>
            <Split />
          </Button>
          <Button size="icon-sm" variant="ghost" aria-label="Mit nächstem verbinden" title="Mit dem nächsten Untertitel verbinden" onClick={() => setCues((c) => mergeWithNext(c, index))} disabled={readOnly || isLast}>
            <Merge />
          </Button>
          <Button size="icon-sm" variant="ghost" aria-label="Untertitel löschen" title="Löschen" onClick={() => setCues((c) => removeCue(c, index))} disabled={readOnly}>
            <Trash2 />
          </Button>
        </div>
      </div>
      <Textarea
        ref={area}
        rows={2}
        value={text}
        readOnly={readOnly}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && !e.shiftKey) {
            e.preventDefault();
            commit();
          }
        }}
        aria-label={`Text von Untertitel ${index + 1}`}
        className="min-h-0 resize-none text-[13px]"
      />
      <button type="button" className="flex cursor-pointer items-center gap-1 self-start border-0 bg-transparent p-0 text-micro text-muted hover:text-text" onClick={() => setOpen(!open)} aria-expanded={open}>
        {open ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
        Wörter ({words.length})
      </button>
      {open && (
        <div className="grid grid-cols-[1fr_auto_auto] items-center gap-x-1.5 gap-y-0.5 pl-3 text-micro">
          {words.map((w, wi) => (
            <WordRow
              key={wi}
              text={w.text}
              start={w.start_ms}
              end={w.end_ms}
              readOnly={readOnly}
              onSeek={() => onSeek(w.start_ms)}
              onChange={(s, e) => setCues((c) => updateCue(c, index, (x) => retimeWord(x, wi, s, e)))}
            />
          ))}
        </div>
      )}
    </li>
  );
});

function TimeInput({ label, value, onCommit, readOnly }: { label: string; value: number; onCommit: (v: string) => void; readOnly: boolean }) {
  const [v, setV] = useState(toSec(value));
  useEffect(() => setV(toSec(value)), [value]);
  return (
    <input
      aria-label={label}
      title={`${label} in Sekunden (${formatTimecode(value)})`}
      className="w-14 rounded-[3px] border border-transparent bg-transparent px-1 text-right font-mono text-micro text-text hover:border-line focus:border-line-strong focus:outline-none"
      value={v}
      readOnly={readOnly}
      onChange={(e) => setV(e.target.value)}
      onBlur={() => v !== toSec(value) && onCommit(v)}
      onKeyDown={(e) => e.key === 'Enter' && (e.currentTarget as HTMLInputElement).blur()}
    />
  );
}

function WordRow({ text, start, end, readOnly, onSeek, onChange }: { text: string; start: number; end: number; readOnly: boolean; onSeek: () => void; onChange: (s: number, e: number) => void }) {
  return (
    <>
      <button type="button" className="cursor-pointer truncate border-0 bg-transparent p-0 text-left text-text hover:underline" onClick={onSeek} title="Hierhin springen">
        {text}
      </button>
      <TimeInput label={`Anfang von „${text}“`} value={start} readOnly={readOnly} onCommit={(v) => onChange(fromSec(v) ?? start, end)} />
      <TimeInput label={`Ende von „${text}“`} value={end} readOnly={readOnly} onCommit={(v) => onChange(start, fromSec(v) ?? end)} />
    </>
  );
}
