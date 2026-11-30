import { cn } from '@fanout/ui/cn';
import { BrandMark } from '@fanout/ui/components/misc';
import { useQuery } from '@tanstack/react-query';
import { CalendarDays, ChevronLeft, ClipboardCheck, Layers, LogOut, RefreshCw, Share, X } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { api, keys } from '../api';
import { canAnywhere, useLogout, useMe } from '../auth';
import { applyUpdate, dismissInstallHint, installHintDismissed, isIosBrowser, useUpdateAvailable } from '../pwa';
import { goBack, Link, useLocation } from '../router';
import { Sheet } from './Sheet';
import { TouchButton } from './common';

/** Top bar of a screen: title, optional back button and actions. Sticky, below the status bar / notch. */
export function TopBar({ title, back, actions }: { title: ReactNode; back?: string; actions?: ReactNode }) {
  return (
    <header className="sticky top-0 z-30 border-b border-line bg-canvas/90 pt-safe backdrop-blur-md">
      <div className="flex h-13 items-center gap-1 px-safe">
        {back !== undefined && (
          <button
            type="button"
            onClick={() => goBack(back)}
            aria-label="Zurück"
            className="-ml-2 grid size-11 shrink-0 cursor-pointer place-items-center rounded-md hover:bg-surface-raised"
          >
            <ChevronLeft className="size-6" />
          </button>
        )}
        <h1 className="min-w-0 flex-1 truncate text-lg font-semibold">{title}</h1>
        {actions}
      </div>
    </header>
  );
}

const TABS = [
  { to: '/', label: 'Freigaben', icon: ClipboardCheck, match: (p: string) => p === '/' || p.startsWith('/post') || p.startsWith('/vorschlag') },
  { to: '/entwuerfe', label: 'Vorbereitet', icon: Layers, match: (p: string) => p.startsWith('/entwuerfe') },
  { to: '/woche', label: 'Woche', icon: CalendarDays, match: (p: string) => p.startsWith('/woche') },
];

/** Count of things waiting for the user, for the tab badge. */
function useQueueCount(): number {
  const posts = useQuery({ queryKey: keys.posts('in_review'), queryFn: () => api.posts({ status: 'in_review' }) });
  const proposals = useQuery({ queryKey: keys.proposals('pending'), queryFn: () => api.proposals('pending') });
  const tasks = useQuery({ queryKey: keys.manualTasks, queryFn: () => api.manualTasks('open') });
  return (posts.data?.length ?? 0) + (proposals.data?.length ?? 0) + (tasks.data?.length ?? 0);
}

function BottomNav() {
  const { pathname } = useLocation();
  const count = useQueueCount();
  return (
    <nav aria-label="Hauptnavigation" className="fixed inset-x-0 bottom-0 z-30 border-t border-line bg-surface/95 pb-safe backdrop-blur-md">
      <ul className="mx-auto flex max-w-xl">
        {TABS.map((tab) => {
          const active = tab.match(pathname);
          const Icon = tab.icon;
          return (
            <li key={tab.to} className="flex-1">
              <Link
                to={tab.to}
                aria-current={active ? 'page' : undefined}
                className={cn('relative flex h-14 flex-col items-center justify-center gap-0.5 text-xs', active ? 'text-primary' : 'text-muted')}
              >
                <span className="relative">
                  <Icon aria-hidden="true" className="size-6" />
                  {tab.to === '/' && count > 0 && (
                    <span className="absolute -top-1.5 -right-3 grid h-4.5 min-w-4.5 place-items-center rounded-full bg-primary px-1 text-micro font-bold text-primary-foreground">
                      {count > 99 ? '99+' : count}
                    </span>
                  )}
                </span>
                <span className={cn(active && 'font-semibold')}>{tab.label}</span>
              </Link>
            </li>
          );
        })}
      </ul>
    </nav>
  );
}

function UpdateBanner() {
  const available = useUpdateAvailable();
  if (!available) return null;
  return (
    <div role="status" className="mx-4 mt-3 flex items-center gap-3 rounded-md border border-primary/50 bg-accent-soft px-3 py-2">
      <RefreshCw aria-hidden="true" className="size-5 shrink-0 text-primary" />
      <span className="flex-1 text-sm">Eine neue Version ist da.</span>
      <TouchButton variant="primary" className="h-9 px-3 text-sm" onClick={applyUpdate}>
        Aktualisieren
      </TouchButton>
    </div>
  );
}

function InstallHint() {
  const [hidden, setHidden] = useState(() => !isIosBrowser() || installHintDismissed());
  if (hidden) return null;
  return (
    <div className="mx-4 mt-3 flex items-start gap-3 rounded-md border border-line bg-surface px-3 py-2.5">
      <Share aria-hidden="true" className="mt-0.5 size-5 shrink-0 text-primary" />
      <p className="flex-1 text-sm">
        <b className="font-semibold">Zum Home-Bildschirm:</b> In Safari auf <i>Teilen</i> tippen und{' '}
        <i>„Zum Home-Bildschirm“</i> wählen – dann öffnet sich Fanout wie eine App.
      </p>
      <button
        type="button"
        aria-label="Hinweis ausblenden"
        className="-mt-1 -mr-1 grid size-9 shrink-0 cursor-pointer place-items-center rounded-md text-muted hover:bg-surface-raised"
        onClick={() => {
          dismissInstallHint();
          setHidden(true);
        }}
      >
        <X className="size-4" />
      </button>
    </div>
  );
}

/** Account button for the top bar: name, sign out. */
export function AccountButton() {
  const me = useMe();
  const logout = useLogout();
  const [open, setOpen] = useState(false);
  const initials = me.name
    .split(/\s+/)
    .map((p) => p[0])
    .filter(Boolean)
    .slice(0, 2)
    .join('')
    .toUpperCase();
  return (
    <>
      <button
        type="button"
        aria-label="Konto"
        onClick={() => setOpen(true)}
        className="grid size-11 cursor-pointer place-items-center rounded-full"
      >
        <span className="grid size-8 place-items-center rounded-full border border-line bg-surface-raised text-xs font-semibold">{initials || '?'}</span>
      </button>
      <Sheet open={open} onOpenChange={setOpen} title="Konto">
        <div className="flex items-center gap-3 py-2">
          <BrandMark hub size={40} />
          <div className="min-w-0">
            <p className="truncate font-semibold">{me.name}</p>
            <p className="truncate text-sm text-muted">{me.email}</p>
          </div>
        </div>
        {!canAnywhere(me, 'post.approve') && (
          <p className="py-2 text-sm text-muted">Du kannst Posts ansehen und kommentieren. Freigeben dürfen andere im Team.</p>
        )}
        <TouchButton variant="danger" className="my-3 w-full" disabled={logout.isPending} onClick={() => logout.mutate()}>
          <LogOut aria-hidden="true" />
          Abmelden
        </TouchButton>
      </Sheet>
    </>
  );
}

/** Screen frame: content above the bottom navigation. */
export function Shell({ children, nav = true }: { children: ReactNode; nav?: boolean }) {
  return (
    <div className={cn('mx-auto min-h-dvh max-w-xl', nav && 'pb-[calc(3.5rem+env(safe-area-inset-bottom))]')}>
      {children}
      {nav && <BottomNav />}
    </div>
  );
}

/** Notices below the top bar: a waiting update everywhere, the iOS install hint where `install` is set. */
export function Hints({ install = false }: { install?: boolean }) {
  return (
    <>
      <UpdateBanner />
      {install && <InstallHint />}
    </>
  );
}
