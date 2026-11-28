import { Autocomplete } from '@base-ui/react/autocomplete';
import { ChevronDown } from 'lucide-react';
import { cn } from '../cn';
import { fieldControl } from './input';
import { popupItem, popupSurface } from './select';

/**
 * Free-text input with suggestions (replaces `<input list>` + `<datalist>`): the user may type anything or
 * pick a known value. Suggestions are filtered as the user types; the chevron opens the full list.
 */
export function Combobox({
  value,
  onChange,
  suggestions,
  id,
  placeholder,
  readOnly,
  disabled,
  emptyText = 'Keine Vorschläge',
  className,
  'aria-label': ariaLabel,
}: {
  value: string;
  onChange: (value: string) => void;
  suggestions: string[];
  id?: string;
  placeholder?: string;
  readOnly?: boolean;
  disabled?: boolean;
  emptyText?: string;
  className?: string;
  'aria-label'?: string;
}) {
  return (
    <Autocomplete.Root items={suggestions} value={value} onValueChange={(v) => onChange(v)} openOnInputClick={!readOnly} readOnly={readOnly} disabled={disabled}>
      <div className={cn('relative', className)}>
        <Autocomplete.Input id={id} aria-label={ariaLabel} placeholder={placeholder} readOnly={readOnly} className={cn(fieldControl, 'h-7.5 pr-7')} />
        {!readOnly && suggestions.length > 0 && (
          <Autocomplete.Trigger
            aria-label="Vorschläge anzeigen"
            disabled={disabled}
            className="absolute top-1/2 right-1 grid size-5.5 -translate-y-1/2 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised hover:text-text"
          >
            <ChevronDown aria-hidden="true" className="size-3.5" />
          </Autocomplete.Trigger>
        )}
      </div>
      <Autocomplete.Portal>
        <Autocomplete.Positioner sideOffset={4} className="z-50 outline-none">
          <Autocomplete.Popup className={cn(popupSurface, 'w-[var(--anchor-width)] max-w-[var(--available-width)]')}>
            <Autocomplete.Empty>
              <div className="px-2 py-2 text-xs text-muted">{emptyText}</div>
            </Autocomplete.Empty>
            <Autocomplete.List className="max-h-[min(280px,var(--available-height))] overflow-y-auto outline-none data-[empty]:p-0">
              {(item: string) => (
                <Autocomplete.Item key={item} value={item} className={popupItem}>
                  <span className="min-w-0 truncate">{item}</span>
                </Autocomplete.Item>
              )}
            </Autocomplete.List>
          </Autocomplete.Popup>
        </Autocomplete.Positioner>
      </Autocomplete.Portal>
    </Autocomplete.Root>
  );
}
