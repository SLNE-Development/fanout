import { WindowControls } from '../components/WindowControls';
import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { Input, Label } from '@fanout/ui/components/input';
import { BrandMark } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { CircleCheck, CircleX, LoaderCircle, Moon, Sun, X } from 'lucide-react';
import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { errorMessage, session, type Me } from '../lib/hub';
import { useTheme } from '../lib/theme';

type RecentHub = { url: string; email: string; at: number };
const RECENT_KEY = 'fanout.recentHubs';
const DEFAULT_HUB = 'http://localhost:8080';

function readRecent(): RecentHub[] {
  try {
    const list = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]') as RecentHub[];
    return Array.isArray(list) ? list.filter((r) => typeof r.url === 'string') : [];
  } catch {
    return [];
  }
}

function writeRecent(list: RecentHub[]) {
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(list.slice(0, 6)));
  } catch {
    // ignore
  }
}

/** Adds a scheme if missing (http for the local machine, https otherwise) and drops a trailing slash. */
export function normalizeHubInput(raw: string): string {
  const value = raw.trim();
  if (!value) return '';
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(value)
    ? value
    : /^(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/i.test(value)
      ? `http://${value}`
      : `https://${value}`;
  try {
    return new URL(withScheme).toString().replace(/\/+$/, '');
  } catch {
    return withScheme;
  }
}

function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

type Probe = { state: 'idle' } | { state: 'checking' } | { state: 'ok' } | { state: 'fail'; message: string };

export function Login({ onLoggedIn }: { onLoggedIn: (hubUrl: string, me: Me) => void }) {
  const [recent, setRecent] = useState<RecentHub[]>(readRecent);
  const [hubUrl, setHubUrl] = useState(() => recent[0]?.url ?? DEFAULT_HUB);
  const [email, setEmail] = useState(() => recent[0]?.email ?? '');
  const [password, setPassword] = useState('');
  const [remember, setRemember] = useState(true);
  const [probe, setProbe] = useState<Probe>({ state: 'idle' });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [theme, setTheme] = useTheme();
  const passwordRef = useRef<HTMLInputElement>(null);
  const ids = { hub: useId(), email: useId(), password: useId() };

  useEffect(() => {
    const target = normalizeHubInput(hubUrl);
    if (!target) {
      setProbe({ state: 'idle' });
      return;
    }
    // Clear the old result while typing; "Prüfe Adresse…" appears only once the debounced check starts.
    setProbe({ state: 'idle' });
    let current = true;
    const timer = setTimeout(() => {
      setProbe({ state: 'checking' });
      session
        .probe(target)
        .then((res) => {
          if (!current) return;
          setProbe(res.ok ? { state: 'ok' } : { state: 'fail', message: `Unter dieser Adresse antwortet kein Fanout Hub (Status ${res.status}).` });
        })
        .catch((err) => current && setProbe({ state: 'fail', message: errorMessage(err) }));
    }, 450);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [hubUrl]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const url = normalizeHubInput(hubUrl);
    if (!url || !email.trim() || !password) {
      setError('Bitte Hub-Adresse, E-Mail und Passwort angeben.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const me = await session.login(url, email.trim(), password, remember);
      const next = [{ url, email: email.trim(), at: Date.now() }, ...recent.filter((r) => r.url !== url)];
      writeRecent(next);
      onLoggedIn(url, me);
    } catch (err) {
      setError(errorMessage(err));
      setBusy(false);
    }
  };

  const pick = (r: RecentHub) => {
    setHubUrl(r.url);
    setEmail(r.email);
    setPassword('');
    passwordRef.current?.focus();
  };

  const forget = (url: string) => {
    const next = recent.filter((r) => r.url !== url);
    setRecent(next);
    writeRecent(next);
  };

  return (
    <div className="grid h-screen grid-rows-[40px_minmax(0,1fr)] bg-canvas text-text">
      <header className="flex items-center gap-2.5 border-b border-line bg-surface pr-0 pl-2.5" data-tauri-drag-region>
        <BrandMark size={24} />
        <span className="font-brand text-[15px] font-bold" data-tauri-drag-region>
          Fanout Studio
        </span>
        <span className="flex-1 self-stretch" data-tauri-drag-region />
        <Button
          variant="ghost"
          size="icon"
          aria-label={theme === 'dark' ? 'Helles Design verwenden' : 'Dunkles Design verwenden'}
          onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
        >
          {theme === 'dark' ? <Sun /> : <Moon />}
        </Button>
        <WindowControls />
      </header>
      <main className="grid place-items-center overflow-y-auto px-5 py-10">
        <div className="grid w-full max-w-[760px] grid-cols-2 gap-7">
          <div className="flex flex-col justify-center gap-[18px]">
            <BrandMark size={72} />
            <h1 className="font-brand text-[34px] leading-tight font-bold">Fanout Studio</h1>
            <p className="text-[14px] text-muted">
              Ein Video hochladen, Texte setzen, einmal planen – YouTube, TikTok und Instagram übernimmt dein Hub.
            </p>
            {recent.length > 0 && (
              <div className="flex flex-col gap-2">
                <h2 className="pt-2 text-[11px] font-semibold tracking-wider text-muted uppercase">Zuletzt verbunden</h2>
                <ul className="m-0 flex list-none flex-col gap-2 p-0">
                  {recent.map((r) => (
                    <li key={r.url} className="flex items-center gap-1">
                      <button
                        type="button"
                        onClick={() => pick(r)}
                        className={cn(
                          'flex h-10 min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-sm border border-line px-2.5 text-left text-[13px] hover:border-line-strong',
                          normalizeHubInput(hubUrl) === r.url && 'border-primary',
                        )}
                      >
                        <span aria-hidden="true" className="size-[7px] shrink-0 rounded-full bg-muted" />
                        <span className="truncate font-mono">{hostOf(r.url)}</span>
                        <span className="ml-auto truncate text-[11.5px] text-muted">{r.email || 'Entwicklung'}</span>
                      </button>
                      <Button variant="ghost" size="icon" aria-label={`${hostOf(r.url)} aus der Liste entfernen`} onClick={() => forget(r.url)}>
                        <X />
                      </Button>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </div>

          <form onSubmit={submit} className="flex flex-col gap-4 rounded-md border border-line bg-surface p-[22px]" noValidate>
            <h2 className="text-[15px] font-semibold">Mit Hub verbinden</h2>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor={ids.hub}>Hub-Adresse</Label>
              <Input
                id={ids.hub}
                className="font-mono"
                type="url"
                inputMode="url"
                autoComplete="url"
                spellCheck={false}
                value={hubUrl}
                onChange={(e) => setHubUrl(e.target.value)}
                placeholder="https://hub.example.de"
                aria-describedby={`${ids.hub}-status`}
              />
              <p id={`${ids.hub}-status`} className="flex min-h-4 items-center gap-1.5 text-xs" aria-live="polite">
                {probe.state === 'checking' && (
                  <>
                    <LoaderCircle aria-hidden="true" className="size-3.5 animate-spin text-muted" />
                    <span className="text-muted">Prüfe Adresse…</span>
                  </>
                )}
                {probe.state === 'ok' && (
                  <>
                    <CircleCheck aria-hidden="true" className="size-3.5 text-success" />
                    <span className="text-success">Fanout Hub gefunden</span>
                  </>
                )}
                {probe.state === 'fail' && (
                  <>
                    <CircleX aria-hidden="true" className="size-3.5 shrink-0 text-danger" />
                    <span className="text-danger">{probe.message}</span>
                  </>
                )}
              </p>
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor={ids.email}>E-Mail</Label>
              <Input id={ids.email} type="email" autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} required />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor={ids.password}>Passwort</Label>
              <Input
                id={ids.password}
                ref={passwordRef}
                type="password"
                autoComplete="current-password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
              />
            </div>
            <label className="flex cursor-pointer items-center gap-2 text-xs">
              <Checkbox checked={remember} onCheckedChange={(v) => setRemember(v)} />
              Angemeldet bleiben (Zugang sicher im Schlüsselbund speichern)
            </label>
            {error && (
              <p role="alert" className="rounded-sm border border-danger px-2.5 py-2 text-xs text-danger">
                {error}
              </p>
            )}
            <Button type="submit" variant="primary" size="lg" disabled={busy}>
              {busy && <LoaderCircle className="animate-spin" />}
              {busy ? 'Melde an…' : 'Anmelden'}
            </Button>
          </form>
        </div>
      </main>
    </div>
  );
}
