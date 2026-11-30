import { Check, Copy } from 'lucide-react';
import { type RefObject, useCallback, useEffect, useRef, useState } from 'react';
import { Button, type ButtonProps } from './button';
import { useOptionalToast } from './toast';

/** Legacy copy through a hidden textarea – works where `navigator.clipboard` does not (plain http, older WebViews). */
function copyWithSelection(text: string): boolean {
  const active = document.activeElement as HTMLElement | null;
  const area = document.createElement('textarea');
  area.value = text;
  area.setAttribute('readonly', '');
  area.style.position = 'fixed';
  area.style.top = '0';
  area.style.left = '0';
  area.style.opacity = '0';
  document.body.appendChild(area);
  area.select();
  let ok = false;
  try {
    ok = document.execCommand('copy');
  } catch {
    ok = false;
  }
  area.remove();
  active?.focus?.();
  return ok;
}

/** Copies text to the clipboard. Resolves false when neither the Clipboard API nor the fallback worked. */
export async function copyText(text: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // fall through to the selection fallback
    }
  }
  return copyWithSelection(text);
}

/** Selects the text of an element so the user can copy it by hand. */
function selectContents(el: HTMLElement) {
  if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
    el.focus();
    el.select();
    return;
  }
  const range = document.createRange();
  range.selectNodeContents(el);
  const selection = window.getSelection();
  selection?.removeAllRanges();
  selection?.addRange(range);
}

/**
 * `const { copied, copy } = useCopy()` – `copied` is true for `resetMs` after a successful copy. When copying is not
 * possible, `target` (if given) is selected and a toast asks to copy by hand.
 */
export function useCopy({ resetMs = 2000, target }: { resetMs?: number; target?: RefObject<HTMLElement | null> } = {}) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const toast = useOptionalToast();

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const copy = useCallback(
    async (text: string) => {
      const ok = await copyText(text);
      window.clearTimeout(timer.current);
      if (ok) {
        setCopied(true);
        timer.current = window.setTimeout(() => setCopied(false), resetMs);
        return true;
      }
      setCopied(false);
      if (target?.current) selectContents(target.current);
      toast?.error(
        'Kopieren nicht möglich',
        target?.current ? 'Der Text ist markiert – kopiere ihn mit Strg+C (⌘+C).' : 'Der Browser erlaubt hier keinen Zugriff auf die Zwischenablage.',
      );
      return false;
    },
    [resetMs, target, toast],
  );

  return { copied, copy };
}

/** Icon button that copies `value`; shows a check for two seconds afterwards. */
export function CopyButton({
  value,
  label,
  copiedLabel = 'Kopiert',
  target,
  size = 'icon-sm',
  variant = 'ghost',
  className,
  ...props
}: Omit<ButtonProps, 'onClick' | 'children' | 'value'> & {
  value: string;
  /** Accessible name, e.g. "Redirect-URI kopieren". */
  label: string;
  copiedLabel?: string;
  /** Element whose text is selected when the clipboard is not available. */
  target?: RefObject<HTMLElement | null>;
}) {
  const { copied, copy } = useCopy({ target });
  return (
    <Button
      variant={variant}
      size={size}
      aria-label={copied ? copiedLabel : label}
      title={label}
      className={className}
      {...props}
      disabled={!value || props.disabled}
      onClick={() => void copy(value)}
    >
      {copied ? <Check className="text-success" /> : <Copy />}
      <span aria-live="polite" className="sr-only">
        {copied ? copiedLabel : ''}
      </span>
    </Button>
  );
}
