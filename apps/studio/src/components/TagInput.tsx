import { cn } from '@fanout/ui/cn';
import { X } from 'lucide-react';
import { useState } from 'react';

/** Chips plus a text input: Enter or comma adds, Backspace on an empty input removes the last entry. */
export function TagInput({
  id,
  value,
  onChange,
  placeholder = 'hinzufügen…',
  max,
  disabled,
  normalize = (s) => s.trim(),
  ariaLabel,
  invalid,
}: {
  id?: string;
  value: string[];
  onChange: (value: string[]) => void;
  placeholder?: string;
  max?: number;
  disabled?: boolean;
  normalize?: (raw: string) => string;
  ariaLabel?: string;
  invalid?: boolean;
}) {
  const [draft, setDraft] = useState('');
  const full = max !== undefined && value.length >= max;

  const add = (raw: string) => {
    const parts = raw
      .split(',')
      .map(normalize)
      .filter((p) => p.length > 0);
    if (parts.length === 0) return;
    const next = [...value];
    for (const p of parts) if (!next.includes(p) && (max === undefined || next.length < max)) next.push(p);
    onChange(next);
    setDraft('');
  };

  return (
    <div
      className={cn(
        'flex min-h-8.5 w-full flex-wrap items-center gap-1.5 rounded-sm border border-line bg-surface-sunken px-1.5 py-1 focus-within:outline-2 focus-within:outline-primary',
        disabled && 'opacity-60',
        invalid && 'border-danger',
      )}
    >
      {value.map((tag) => (
        <span key={tag} className="inline-flex h-6 items-center gap-1 rounded-full border border-line pr-1 pl-2.5 text-xs">
          {tag}
          {!disabled && (
            <button
              type="button"
              aria-label={`${tag} entfernen`}
              onClick={() => onChange(value.filter((t) => t !== tag))}
              className="grid size-4 cursor-pointer place-items-center rounded-full text-muted hover:bg-surface-raised hover:text-text"
            >
              <X className="size-3" />
            </button>
          )}
        </span>
      ))}
      <input
        id={id}
        aria-label={ariaLabel}
        value={draft}
        disabled={disabled || full}
        placeholder={full ? `max. ${max}` : placeholder}
        onChange={(e) => {
          if (e.target.value.includes(',')) add(e.target.value);
          else setDraft(e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            add(draft);
          } else if (e.key === 'Backspace' && draft === '' && value.length > 0) {
            onChange(value.slice(0, -1));
          }
        }}
        onBlur={() => add(draft)}
        className="h-6 min-w-24 flex-1 border-0 bg-transparent px-1 text-[13px] text-text outline-none placeholder:text-muted"
      />
    </div>
  );
}
