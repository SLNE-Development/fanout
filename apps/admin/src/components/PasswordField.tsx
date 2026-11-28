import { Button } from '@fanout/ui/components/button';
import { useCopy } from '@fanout/ui/components/copy';
import { Input } from '@fanout/ui/components/input';
import { Check, Copy, Eye, EyeOff, Wand2 } from 'lucide-react';
import { useRef, useState } from 'react';
import { generatePassword } from '../format';

export const MIN_PASSWORD_LENGTH = 12;

/** Password input with show/hide, generator and copy buttons. */
export function PasswordField({
  id,
  value,
  onChange,
  invalid,
  autoComplete = 'new-password',
  describedBy,
}: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  invalid?: boolean;
  autoComplete?: string;
  describedBy?: string;
}) {
  const [visible, setVisible] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const { copied, copy } = useCopy({ target: input });

  return (
    <div className="flex items-center gap-1.5">
      <div className="relative min-w-0 flex-1">
        <Input
          ref={input}
          id={id}
          type={visible ? 'text' : 'password'}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          autoComplete={autoComplete}
          spellCheck={false}
          aria-invalid={invalid || undefined}
          aria-describedby={describedBy}
          className="pr-8 font-mono"
        />
        <button
          type="button"
          onClick={() => setVisible((v) => !v)}
          aria-label={visible ? 'Passwort verbergen' : 'Passwort anzeigen'}
          aria-pressed={visible}
          className="absolute top-0 right-0 grid h-full w-8 cursor-pointer place-items-center rounded-sm text-muted hover:text-text"
        >
          {visible ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
        </button>
      </div>
      <Button
        size="icon"
        aria-label="Sicheres Passwort erzeugen"
        title="Sicheres Passwort erzeugen"
        onClick={() => {
          onChange(generatePassword());
          setVisible(true);
        }}
      >
        <Wand2 />
      </Button>
      <Button
        size="icon"
        aria-label={copied ? 'Passwort kopiert' : 'Passwort kopieren'}
        title="Passwort kopieren"
        disabled={!value}
        onClick={() => {
          // Without the Clipboard API the text may have to be copied by hand, which needs it visible.
          if (!window.isSecureContext || !navigator.clipboard) setVisible(true);
          void copy(value);
        }}
      >
        {copied ? <Check className="text-success" /> : <Copy />}
      </Button>
    </div>
  );
}
