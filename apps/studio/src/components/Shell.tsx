import { WindowControls } from './WindowControls';
import { ActionMenu } from '@fanout/ui/components/action-menu';
import { Button } from '@fanout/ui/components/button';
import { BrandMark, Kbd } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useIsFetching, useIsMutating } from '@tanstack/react-query';
import { CalendarDays, ChartLine, Check, Clapperboard, CloudOff, Inbox, LayoutGrid, Library, ListTodo, LogOut, MessagesSquare, Plus, RefreshCw, Repeat, Search, Server, Settings, TrendingUp, Upload } from 'lucide-react';
import { useEffect, useState, type ComponentProps, type ReactNode } from 'react';
import { initials } from '../lib/format';
import { useNewPost } from '../lib/newPost';
import { canAnywhere } from '../lib/permissions';
import { useRouter, type Route } from '../lib/router';
import { hubHost, useSession } from '../lib/session';
import { useSignOut } from '../lib/signOut';
import { useUploads } from '../lib/uploads';
import { CommandPalette } from './CommandPalette';
import { usePendingProposals } from '../screens/Proposals';
import { useOpenTasks } from '../screens/Tasks';

/** One sidebar width, one dock width and one main padding for every screen. */
const SIDEBAR_WIDTH = 250;
const DOCK_WIDTH = 320;

/** The whole window: top bar, activity bar and the screen. */
export function Shell({ children }: { children: ReactNode }) {
  const [paletteOpen, setPaletteOpen] = useState(false);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setPaletteOpen(true);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  return (
    <div className="grid h-screen grid-rows-[40px_minmax(0,1fr)] overflow-clip bg-canvas text-text">
      <TopBar onSearch={() => setPaletteOpen(true)} />
      <div className="flex min-h-0 min-w-0">
        <ActivityBar />
        {children}
      </div>
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
    </div>
  );
}

/** True once `active` has stayed true for `ms` – short loads never flash an indicator. */
function useDelayed(active: boolean, ms: number): boolean {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (!active) {
      setShown(false);
      return;
    }
    const t = setTimeout(() => setShown(true), ms);
    return () => clearTimeout(t);
  }, [active, ms]);
  return shown;
}

/**
 * Loads the user is waiting for: queries without data yet (first load, new filter or period), retries after an
 * error, and saves. Background polling of data already on screen does not count.
 */
function useVisibleSync(): boolean {
  const loading = useIsFetching({
    predicate: (q) => q.state.fetchStatus === 'fetching' && (q.state.data === undefined || q.state.status === 'error'),
  });
  const saving = useIsMutating();
  return useDelayed(loading + saving > 0, 600);
}

function TopBar({ onSearch }: { onSearch: () => void }) {
  const { hubUrl, me, online, logout } = useSession();
  const { navigate } = useRouter();
  const { signOut, switchHub } = useSignOut(logout);
  const newPost = useNewPost();
  const syncing = useVisibleSync();
  const uploads = useUploads();
  const activeUploads = uploads.items.filter((u) => u.status === 'uploading' || u.status === 'queued').length;
  const canCreate = canAnywhere(me, 'post.create');

  return (
    <header className="flex min-w-0 items-center gap-2.5 border-b border-line bg-surface pr-0 pl-2.5" data-tauri-drag-region>
      <BrandMark size={24} />
      <span className="font-brand text-title font-bold whitespace-nowrap" data-tauri-drag-region>
        Fanout Studio
      </span>
      <span className="flex min-w-0 items-center gap-1.5 text-xs" title={`${online ? 'Verbunden mit' : 'Keine Verbindung zu'} ${hubUrl}`}>
        <span aria-hidden="true" className={cn('size-[7px] shrink-0 rounded-full', online ? 'bg-success' : 'bg-danger')} />
        <span className="truncate font-mono text-muted">{hubHost(hubUrl)}</span>
        <span className="sr-only">{online ? 'verbunden' : 'nicht erreichbar'}</span>
      </span>
      <div className="flex min-w-0 flex-1 justify-center" data-tauri-drag-region>
        <button
          type="button"
          onClick={onSearch}
          className="flex h-7 w-full max-w-[380px] cursor-pointer items-center gap-2 rounded-sm border border-line bg-surface-sunken px-2 text-ui text-muted hover:border-line-strong"
        >
          <Search aria-hidden="true" className="size-3.5" />
          <span className="flex-1 truncate text-left">Posts, Seiten und Aktionen suchen…</span>
          <Kbd>Ctrl+K</Kbd>
        </button>
      </div>
      {/* Fixed width so the search box never moves when the state text changes. */}
      <span className={cn('flex w-[132px] shrink-0 items-center justify-end gap-1.5 text-xs font-semibold whitespace-nowrap', !online && 'text-danger')}>
        {!online ? (
          <span role="status" className="flex items-center gap-1.5">
            <CloudOff aria-hidden="true" className="size-3.5" />
            Hub offline
          </span>
        ) : activeUploads > 0 ? (
          <>
            <Upload aria-hidden="true" className="size-3.5 text-primary" />
            {activeUploads === 1 ? '1 Upload läuft' : `${activeUploads} Uploads laufen`}
          </>
        ) : syncing ? (
          <>
            <RefreshCw aria-hidden="true" className="size-3.5 animate-spin text-muted" />
            Synchronisiere…
          </>
        ) : (
          <>
            <Check aria-hidden="true" className="size-3.5 text-success" />
            Synchronisiert
          </>
        )}
      </span>
      {canCreate && (
        <Button onClick={() => void navigate({ name: 'make-video' })} title="Mehrere Clips zu einem Video mit Musik schneiden">
          <Clapperboard />
          Aus Clips erstellen
        </Button>
      )}
      {canCreate && (
        <Button variant="primary" onClick={() => void newPost()}>
          <Plus />
          Neuer Post
        </Button>
      )}
      <ActionMenu
        label={`Konto von ${me.name}`}
        triggerClassName="size-6.5 rounded-full border-line bg-surface-raised text-micro font-semibold"
        trigger={<span aria-hidden="true">{initials(me.name)}</span>}
        items={[
          { label: 'Einstellungen', icon: <Settings />, onSelect: () => void navigate({ name: 'settings', section: 'account' }) },
          { label: 'Anderen Hub verbinden', icon: <Server />, onSelect: () => void switchHub() },
          { label: 'Abmelden', icon: <LogOut />, danger: true, onSelect: () => void signOut() },
        ]}
      />
      <WindowControls />
    </header>
  );
}

function ActivityButton({ label, active, badge, children, ...props }: ComponentProps<'button'> & { label: string; active: boolean; badge?: number }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      aria-current={active ? 'page' : undefined}
      className={cn(
        'relative grid size-8.5 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised hover:text-text [&_svg]:size-5',
        active && 'bg-accent-soft text-primary hover:bg-accent-soft hover:text-primary',
      )}
      {...props}
    >
      {children}
      {!!badge && (
        <span aria-hidden="true" className="absolute -top-0.5 -right-0.5 grid h-4 min-w-4 place-items-center rounded-full bg-primary px-1 text-micro font-semibold text-primary-foreground">
          {badge > 99 ? '99+' : badge}
        </span>
      )}
    </button>
  );
}

function ActivityBar() {
  const { route, navigate } = useRouter();
  const { me } = useSession();
  const is = (...names: Route['name'][]) => names.includes(route.name);
  const go = (r: Route) => void navigate(r);

  return (
    <nav aria-label="Bereiche" className="flex w-[46px] shrink-0 flex-col items-center gap-1 border-r border-line bg-surface py-2">
      <ActivityButton label="Bibliothek" active={is('library', 'composer')} onClick={() => go({ name: 'library' })}>
        <LayoutGrid />
      </ActivityButton>
      <ActivityButton label="Kalender" active={is('calendar')} onClick={() => go({ name: 'calendar' })}>
        <CalendarDays />
      </ActivityButton>
      <ActivityButton label="Serien" active={is('series')} onClick={() => go({ name: 'series' })}>
        <Repeat />
      </ActivityButton>
      {canAnywhere(me, 'comment.view') && (
        <ActivityButton label="Kommentare" active={is('inbox')} onClick={() => go({ name: 'inbox' })}>
          <MessagesSquare />
        </ActivityButton>
      )}
      <ActivityButton label={canAnywhere(me, 'trend.view') ? 'Trends & Ideen' : 'Ideen'} active={is('trends')} onClick={() => go({ name: 'trends' })}>
        <TrendingUp />
      </ActivityButton>
      <TasksButton active={is('tasks')} onClick={() => go({ name: 'tasks' })} />
      {canAnywhere(me, 'analytics.view') && (
        <ActivityButton label="Analytics" active={is('analytics', 'video-analytics')} onClick={() => go({ name: 'analytics' })}>
          <ChartLine />
        </ActivityButton>
      )}
      {canAnywhere(me, 'asset.view') && (
        <ActivityButton label="Assets" active={is('assets')} onClick={() => go({ name: 'assets' })}>
          <Library />
        </ActivityButton>
      )}
      <ProposalsButton active={is('proposals')} onClick={() => go({ name: 'proposals' })} />
      <span className="flex-1" />
      <ActivityButton label="Einstellungen" active={is('settings')} onClick={() => go({ name: 'settings' })}>
        <Settings />
      </ActivityButton>
    </nav>
  );
}

/** Inbox of agent proposals with the number of open ones. */
function ProposalsButton({ active, onClick }: { active: boolean; onClick: () => void }) {
  const pending = usePendingProposals();
  const count = pending.data?.length ?? 0;
  return (
    <ActivityButton label={count > 0 ? `Vorschläge (${count} offen)` : 'Vorschläge'} active={active} badge={count} onClick={onClick}>
      <Inbox />
    </ActivityButton>
  );
}

/** Things to post by hand, with the number of open ones; hidden while there is nothing and never was. */
function TasksButton({ active, onClick }: { active: boolean; onClick: () => void }) {
  const open = useOpenTasks();
  const count = open.data?.length ?? 0;
  if (open.isError && !active) return null;
  return (
    <ActivityButton label={count > 0 ? `Zu erledigen (${count} offen)` : 'Zu erledigen'} active={active} badge={count} onClick={onClick}>
      <ListTodo />
    </ActivityButton>
  );
}

/** Left sidebar; the same width on every screen. */
export function Sidebar({ label, className, children }: { label: string; className?: string; children: ReactNode }) {
  return (
    <aside aria-label={label} className={cn('flex min-h-0 shrink-0 flex-col overflow-y-auto border-r border-line bg-surface', className)} style={{ width: SIDEBAR_WIDTH }}>
      {children}
    </aside>
  );
}

/** Scrollable main work area with the one shared padding. */
export function Main({ className, children, label }: { className?: string; children: ReactNode; label?: string }) {
  return (
    <main aria-label={label} className={cn('min-h-0 min-w-0 flex-1 overflow-y-auto px-6 pt-5 pb-10', className)}>
      {children}
    </main>
  );
}

/** Right dock; the same width on every screen. */
export function Dock({ label, className, children }: { label: string; className?: string; children: ReactNode }) {
  return (
    <aside aria-label={label} className={cn('flex min-h-0 shrink-0 flex-col overflow-y-auto border-l border-line bg-surface', className)} style={{ width: DOCK_WIDTH }}>
      {children}
    </aside>
  );
}
