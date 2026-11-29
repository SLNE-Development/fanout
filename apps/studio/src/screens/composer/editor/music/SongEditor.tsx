/**
 * Monospaced editor for the song text with light syntax highlighting and inline problems. A transparent
 * textarea sits on top of a highlighted copy, so editing, selection and undo stay native.
 */
import { cn } from '@fanout/ui/cn';
import { Fragment, useRef, type ReactNode } from 'react';
import type { SongProblem } from '../../../../lib/synth';

const LINE_KINDS = new Set(['song', 'section', 'arrange', 'master', 'track', 'pattern', 'play', 'auto', 'fx']);

/** Splits one line into highlighted pieces (keyword, key=, "string", comment). */
export function highlightLine(line: string): ReactNode[] {
  const trimmed = line.trimStart();
  if (trimmed.startsWith('#') || trimmed.startsWith('//')) return [<span key="c" className="text-muted italic">{line}</span>];
  const out: ReactNode[] = [];
  const re = /("(?:[^"\\]|\\.)*"?)|([A-Za-z_][\w*.-]*=)|(\S+)|(\s+)/g;
  let first = true;
  let m: RegExpExecArray | null;
  let i = 0;
  while ((m = re.exec(line))) {
    const [text, str, key, word] = m;
    if (str) out.push(<span key={i++} className="text-success">{text}</span>);
    else if (key) out.push(<span key={i++} className="text-[color:var(--accent)]">{text}</span>);
    else if (word && first) {
      out.push(<span key={i++} className={LINE_KINDS.has(word) ? 'font-semibold text-primary' : 'text-danger'}>{text}</span>);
      first = false;
    } else if (word && /^-?\d+(\.\d+)?$/.test(word)) out.push(<span key={i++} className="text-warning">{text}</span>);
    else out.push(<Fragment key={i++}>{text}</Fragment>);
  }
  return out;
}

export function SongEditor({ value, onChange, problems, disabled }: { value: string; onChange: (v: string) => void; problems: SongProblem[]; disabled?: boolean }) {
  const back = useRef<HTMLPreElement>(null);
  const errorLines = new Set(problems.flatMap((p) => (p.line ? [p.line] : [])));
  const lines = value.split('\n');
  const shared = 'm-0 whitespace-pre p-2 font-mono text-[11.5px] leading-[1.55]';
  return (
    <div className="flex flex-col gap-1.5">
      <div className="relative h-72 overflow-hidden rounded-sm border border-line bg-surface-sunken">
        <pre ref={back} aria-hidden="true" className={cn(shared, 'pointer-events-none absolute inset-0 overflow-hidden text-text')}>
          {lines.map((l, i) => (
            <div key={i} className={cn(errorLines.has(i + 1) && 'bg-danger-soft')}>
              {highlightLine(l)}
              {'\n'}
            </div>
          ))}
        </pre>
        <textarea
          aria-label="Songtext"
          spellCheck={false}
          value={value}
          disabled={disabled}
          onChange={(e) => onChange(e.target.value)}
          onScroll={(e) => {
            if (back.current) {
              back.current.scrollTop = e.currentTarget.scrollTop;
              back.current.scrollLeft = e.currentTarget.scrollLeft;
            }
          }}
          className={cn(shared, 'absolute inset-0 h-full w-full resize-none overflow-auto bg-transparent text-transparent caret-[var(--text)] outline-none selection:bg-primary/30')}
        />
      </div>
      {problems.map((p, i) => (
        <p key={i} role="alert" className="text-micro text-danger" title={p.detail}>
          {p.line ? `Zeile ${p.line}${p.column ? `, Spalte ${p.column}` : ''}: ` : ''}
          {p.message}
        </p>
      ))}
    </div>
  );
}
