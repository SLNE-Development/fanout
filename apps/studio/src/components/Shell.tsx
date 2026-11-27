import { WindowControls } from './WindowControls';
import { Button } from '@fanout/ui/components/button';
import { BrandMark, Kbd } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useIsFetching } from '@tanstack/react-query';
import { CalendarDays, ChartLine, Check, CloudOff, LayoutGrid, LogOut, Music, Plus, RefreshCw, Search, Settings, Upload } from 'lucide-react';
import { useEffect, useState, type ComponentProps, type ReactNode } from 'react';
import { initials } from '../lib/format';
import { useNewPost } from '../lib/newPost';
import { canAnywhere } from '../lib/permissions';
import { useRouter, type Route } from '../lib/router';
import { hubHost, useSession } from '../lib/session';
import { useUploads } from '../lib/uploads';
import { ActionMenu } from './ActionMenu';
import { CommandPalette } from './CommandPalette';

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
    <div className="grid h-screen grid-rows-[40px_minmax(0,1fr)] overflow-hidden bg-canvas text-text">
      <TopBar onSearch={() => setPaletteOpen(true)} />
      <div className="flex min-h-0 min-w-0">
        <ActivityBar />
        {children}
      </div>
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
    </div>
  );
}

function TopBar({ onSearch }: { onSearch: () => void }) {
  const { hubUrl, me, online, logout } = useSession();
  const { navigate } = useRouter();
  const newPost = useNewPost();
  const fetching = useIsFetching();
  const uploads = useUploads();
  const activeUploads = uploads.items.filter((u) => u.status === 'uploading' || u.status === 'queued').length;
  const canCreate = canAnywhere(me, 'post.create');

  return (
    <header className="flex min-w-0 items-center gap-2.5 border-b border-line bg-surface pr-0 pl-2.5" data-tauri-drag-region>
      <BrandMark size={24} />
      <span className="font-brand text-[15px] font-bold whitespace-nowrap" data-tauri-drag-region>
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
          className="flex h-7 w-full max-w-[380px] cursor-pointer items-center gap-2 rounded-sm border border-line bg-surface-sunken px-2 text-[12.5px] text-muted hover:border-line-strong"
        >
          <Search aria-hidden="true" className="size-3.5" />
          <span className="flex-1 truncate text-left">Posts, Seiten und Aktionen suchen…</span>
          <Kbd>Ctrl+K</Kbd>
        </button>
      </div>
      <span className={cn('flex items-center gap-1.5 text-xs font-semibold whitespace-nowrap', !online && 'text-danger')} aria-live="polite">
        {!online ? (
          <>
            <CloudOff aria-hidden="true" className="size-3.5" />
            Hub offline
          </>
        ) : activeUploads > 0 ? (
          <>
            <Upload aria-hidden="true" className="size-3.5 text-primary" />
            {activeUploads === 1 ? '1 Upload läuft' : `${activeUploads} Uploads laufen`}
          </>
        ) : fetching > 0 ? (
          <>
            <RefreshCw aria-hidden="true" className="size-3.5 animate-spin text-muted" />
            Synchronisiere…
          </>
        ) : (
          <>
            <Check aria-hidden="true" className="size-3.5 text-success" />
            Synchron
          </>
        )}
      </span>
      {canCreate && (
        <Button variant="primary" onClick={() => void newPost()}>
          <Plus />
          Neuer Post
        </Button>
      )}
      <ActionMenu
        label={`Konto von ${me.name}`}
        triggerClassName="size-6.5 rounded-full border-line bg-surface-raised text-[11px] font-semibold"
        trigger={<span aria-hidden="true">{initials(me.name)}</span>}
        items={[
          { label: 'Einstellungen', icon: <Settings />, onSelect: () => void navigate({ name: 'settings', section: 'account' }) },
          { label: 'Abmelden', icon: <LogOut />, danger: true, onSelect: () => void logout() },
        ]}
      />
      <WindowControls />
    </header>
  );
}

function ActivityButton({ label, active, children, ...props }: ComponentProps<'button'> & { label: string; active: boolean }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      aria-current={active ? 'page' : undefined}
      className={cn(
        'grid size-8.5 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised hover:text-text [&_svg]:size-5',
        active && 'bg-accent-soft text-primary hover:bg-accent-soft hover:text-primary',
      )}
      {...props}
    >
      {children}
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
      {canAnywhere(me, 'analytics.view') && (
        <ActivityButton label="Analytics" active={is('analytics', 'video-analytics')} onClick={() => go({ name: 'analytics' })}>
          <ChartLine />
        </ActivityButton>
      )}
      {canAnywhere(me, 'asset.view') && (
        <ActivityButton label="Assets" active={is('assets')} onClick={() => go({ name: 'assets' })}>
          <Music />
        </ActivityButton>
      )}
      <span className="flex-1" />
      <ActivityButton label="Einstellungen" active={is('settings')} onClick={() => go({ name: 'settings' })}>
        <Settings />
      </ActivityButton>
    </nav>
  );
}

/** Optional left sidebar (250px by default). */
export function Sidebar({ label, width = 250, className, children }: { label: string; width?: number; className?: string; children: ReactNode }) {
  return (
    <aside aria-label={label} className={cn('flex min-h-0 shrink-0 flex-col overflow-y-auto border-r border-line bg-surface', className)} style={{ width }}>
      {children}
    </aside>
  );
}

/** Scrollable main work area. */
export function Main({ className, children, label }: { className?: string; children: ReactNode; label?: string }) {
  return (
    <main aria-label={label} className={cn('min-h-0 min-w-0 flex-1 overflow-y-auto px-[22px] pt-5 pb-10', className)}>
      {children}
    </main>
  );
}

/** Optional right dock. */
export function Dock({ label, width = 330, className, children }: { label: string; width?: number; className?: string; children: ReactNode }) {
  return (
    <aside aria-label={label} className={cn('flex min-h-0 shrink-0 flex-col overflow-y-auto border-l border-line bg-surface', className)} style={{ width }}>
      {children}
    </aside>
  );
}

/** Uppercase sidebar section label. */
export function SideLabel({ children, className }: { children: ReactNode; className?: string }) {
  return <h2 className={cn('m-0 px-3 pt-3.5 pb-1.5 text-[11px] font-semibold tracking-wider text-muted uppercase', className)}>{children}</h2>;
}
