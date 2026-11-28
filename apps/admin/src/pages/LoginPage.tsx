import { Button } from '@fanout/ui/components/button';
import { Input, Label } from '@fanout/ui/components/input';
import { BrandMark } from '@fanout/ui/components/misc';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Eye, EyeOff, Lock } from 'lucide-react';
import { type FormEvent, useEffect, useState } from 'react';
import { api, keys } from '../api';
import { Notice } from '@fanout/ui/components/notice';
import { InlineError, Spinner } from '@fanout/ui/components/state';
import { PermissionName } from '../components/common';
import { PERM } from '../auth';
import { navigate, useLocation } from '../router';

/** Only same-origin paths are accepted as redirect targets. */
function safeNext(value: string | null): string {
  if (!value || !value.startsWith('/') || value.startsWith('//') || value.startsWith('/login')) return '/';
  return value;
}

export function LoginPage() {
  const { search } = useLocation();
  const next = safeNext(search.get('next'));
  const queryClient = useQueryClient();

  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);

  useEffect(() => {
    document.title = 'Anmelden · Fanout Hub';
  }, []);

  // Already signed in (e.g. reopened /login)? Then go straight on.
  const existing = useQuery({ queryKey: keys.me, queryFn: api.me, retry: false, staleTime: 0 });
  useEffect(() => {
    if (existing.isSuccess) navigate(next, { replace: true });
  }, [existing.isSuccess, next]);

  const login = useMutation({
    mutationFn: () => api.login(email.trim(), password),
    onSuccess: ({ user }) => {
      queryClient.clear();
      queryClient.setQueryData(keys.me, user);
      navigate(next, { replace: true });
    },
  });

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!email.trim() || !password) return;
    login.mutate();
  }

  return (
    <div className="grid min-h-full place-items-center bg-canvas px-5 py-10">
      <div className="flex w-full max-w-[380px] flex-col gap-[22px]">
        <div className="flex flex-col items-center gap-3.5">
          <BrandMark hub size={56} />
          <h1 className="font-brand text-2xl font-bold">Fanout Hub</h1>
          <span className="text-muted">Administration</span>
        </div>

        <form onSubmit={submit} className="flex flex-col gap-4 rounded-md border border-line bg-surface p-[22px]" noValidate>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="login-email">E-Mail</Label>
            <Input
              id="login-email"
              type="email"
              autoComplete="username"
              autoFocus
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              aria-invalid={login.isError || undefined}
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="login-password">Passwort</Label>
            <div className="relative">
              <Input
                id="login-password"
                type={showPassword ? 'text' : 'password'}
                autoComplete="current-password"
                required
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                aria-invalid={login.isError || undefined}
                className="pr-9"
              />
              <button
                type="button"
                onClick={() => setShowPassword((v) => !v)}
                aria-label={showPassword ? 'Passwort verbergen' : 'Passwort anzeigen'}
                aria-pressed={showPassword}
                className="absolute top-0 right-0 grid h-full w-8 cursor-pointer place-items-center rounded-sm text-muted hover:text-text"
              >
                {showPassword ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
              </button>
            </div>
          </div>
          <InlineError error={login.error} />
          <Button type="submit" variant="primary" size="lg" disabled={login.isPending || !email.trim() || !password}>
            {login.isPending && <Spinner />}
            Anmelden
          </Button>
        </form>

        <Notice className="text-muted">
          <span>
            Nur Konten mit dem Recht <PermissionName permission={PERM.adminAccess} />. Alle anderen melden sich in{' '}
            <b className="font-semibold text-text">Fanout Studio</b> an.
          </span>
        </Notice>
        <p className="flex items-center justify-center gap-1.5 text-center font-mono text-xs text-muted">
          <Lock aria-hidden="true" className="size-3" />
          {window.location.host}
        </p>
      </div>
    </div>
  );
}
