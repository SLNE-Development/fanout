import { Input, Label } from '@fanout/ui/components/input';
import { BrandMark } from '@fanout/ui/components/misc';
import { InlineError, Spinner } from '@fanout/ui/components/state';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Eye, EyeOff, Lock } from 'lucide-react';
import { type FormEvent, useEffect, useState } from 'react';
import { api, keys } from '../api';
import { TouchButton } from '../components/common';
import { navigate, useLocation } from '../router';

/** Only in-app paths are accepted as redirect targets. */
function safeNext(value: string | null): string {
  if (!value || !value.startsWith('/') || value.startsWith('//') || value.startsWith('/login')) return '/';
  return value;
}

export function LoginScreen() {
  const { search } = useLocation();
  const next = safeNext(search.get('next'));
  const queryClient = useQueryClient();
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);

  useEffect(() => {
    document.title = 'Anmelden · Fanout';
  }, []);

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
    <div className="flex min-h-dvh flex-col justify-center px-safe pt-safe pb-safe">
      <div className="mx-auto flex w-full max-w-sm flex-col gap-6 py-8">
        <div className="flex flex-col items-center gap-3">
          <BrandMark hub size={64} />
          <h1 className="font-brand text-2xl font-bold">Fanout</h1>
          <p className="text-center text-muted">Prüfen, freigeben und kommentieren – auch unterwegs.</p>
        </div>

        <form onSubmit={submit} noValidate className="flex flex-col gap-4 rounded-lg border border-line bg-surface p-5">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="login-email" className="text-sm">
              E-Mail
            </Label>
            <Input
              id="login-email"
              type="email"
              inputMode="email"
              autoComplete="username"
              autoCapitalize="none"
              autoCorrect="off"
              required
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              aria-invalid={login.isError || undefined}
              className="h-11"
            />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="login-password" className="text-sm">
              Passwort
            </Label>
            <div className="relative">
              <Input
                id="login-password"
                type={showPassword ? 'text' : 'password'}
                autoComplete="current-password"
                required
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                aria-invalid={login.isError || undefined}
                className="h-11 pr-12"
              />
              <button
                type="button"
                onClick={() => setShowPassword((v) => !v)}
                aria-label={showPassword ? 'Passwort verbergen' : 'Passwort anzeigen'}
                aria-pressed={showPassword}
                className="absolute top-0 right-0 grid h-full w-11 cursor-pointer place-items-center text-muted"
              >
                {showPassword ? <EyeOff className="size-5" /> : <Eye className="size-5" />}
              </button>
            </div>
          </div>
          <InlineError error={login.error} className="text-sm" />
          <TouchButton type="submit" variant="primary" disabled={login.isPending || !email.trim() || !password}>
            {login.isPending && <Spinner />}
            Anmelden
          </TouchButton>
        </form>

        <p className="flex items-center justify-center gap-1.5 text-center font-mono text-xs text-muted">
          <Lock aria-hidden="true" className="size-3" />
          {window.location.host}
        </p>
      </div>
    </div>
  );
}
