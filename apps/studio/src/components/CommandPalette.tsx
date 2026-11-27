import { Dialog } from '@fanout/ui/components/dialog';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { CalendarDays, ChartLine, FileText, LayoutGrid, Music, Plus, Search, Settings } from 'lucide-react';
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { hub } from '../lib/hub';
import { useNewPost } from '../lib/newPost';
import { canAnywhere } from '../lib/permissions';
import { keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { StatusBadge } from './ui';

type Item = { id: string; group: string; label: string; icon: ReactNode; meta?: ReactNode; run: () => void };

function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const t = setTimeout(() => setV(value), ms);
    return () => clearTimeout(t);
  }, [value, ms]);
  return v;
}

/** Ctrl+K: jump to pages, run actions or open posts by title. */
export function CommandPalette({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const { navigate } = useRouter();
  const { me } = useSession();
  const newPost = useNewPost();
  const q = useDebounced(query.trim(), 200);

  const posts = useQuery({
    queryKey: keys.posts({ q }),
    queryFn: () => hub.posts({ q }),
    enabled: open && q.length >= 2,
  });

  useEffect(() => {
    if (open) {
      setQuery('');
      setActive(0);
    }
  }, [open]);

  const items = useMemo<Item[]>(() => {
    const close = (fn: () => void) => () => {
      onOpenChange(false);
      fn();
    };
    const pages: Item[] = [
      { id: 'p-lib', group: 'Seiten', label: 'Bibliothek', icon: <LayoutGrid />, run: close(() => void navigate({ name: 'library' })) },
      { id: 'p-cal', group: 'Seiten', label: 'Kalender', icon: <CalendarDays />, run: close(() => void navigate({ name: 'calendar' })) },
      ...(canAnywhere(me, 'analytics.view')
        ? [{ id: 'p-ana', group: 'Seiten', label: 'Analytics', icon: <ChartLine />, run: close(() => void navigate({ name: 'analytics' })) }]
        : []),
      ...(canAnywhere(me, 'asset.view') ? [{ id: 'p-ass', group: 'Seiten', label: 'Assets', icon: <Music />, run: close(() => void navigate({ name: 'assets' })) }] : []),
      { id: 'p-set', group: 'Seiten', label: 'Einstellungen', icon: <Settings />, run: close(() => void navigate({ name: 'settings' })) },
      { id: 'p-tpl', group: 'Seiten', label: 'Text-Vorlagen', icon: <FileText />, run: close(() => void navigate({ name: 'settings', section: 'templates' })) },
    ];
    const actions: Item[] = canAnywhere(me, 'post.create')
      ? [{ id: 'a-new', group: 'Aktionen', label: 'Neuer Post – Video auswählen', icon: <Plus />, run: close(() => void newPost()) }]
      : [];
    const needle = query.trim().toLowerCase();
    const filtered = [...actions, ...pages].filter((i) => !needle || i.label.toLowerCase().includes(needle));
    const postItems: Item[] =
      q.length >= 2
        ? (posts.data ?? []).slice(0, 8).map((p) => ({
            id: `post-${p.id}`,
            group: 'Posts',
            label: p.title || 'Ohne Titel',
            icon: <FileText />,
            meta: <StatusBadge status={p.status} />,
            run: close(() => void navigate({ name: 'composer', postId: p.id })),
          }))
        : [];
    return [...filtered, ...postItems];
  }, [me, navigate, newPost, onOpenChange, posts.data, q, query]);

  useEffect(() => setActive((a) => Math.min(a, Math.max(0, items.length - 1))), [items.length]);

  let lastGroup = '';
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Suchen" className="top-[18%] w-[560px] translate-y-0">
      <div className="-m-4 flex flex-col">
        <div className="flex items-center gap-2 border-b border-line px-3">
          <Search aria-hidden="true" className="size-4 text-muted" />
          <input
            autoFocus
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-list"
            aria-activedescendant={items[active] ? `palette-${items[active].id}` : undefined}
            aria-label="Posts, Seiten und Aktionen suchen"
            placeholder="Posts, Seiten und Aktionen suchen…"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                setActive((a) => Math.min(items.length - 1, a + 1));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setActive((a) => Math.max(0, a - 1));
              } else if (e.key === 'Enter') {
                e.preventDefault();
                items[active]?.run();
              }
            }}
            className="h-10 flex-1 border-0 bg-transparent text-[14px] text-text outline-none placeholder:text-muted"
          />
        </div>
        <ul id="palette-list" role="listbox" aria-label="Ergebnisse" className="m-0 max-h-[50vh] list-none overflow-y-auto p-1.5">
          {items.map((item, i) => {
            const header = item.group !== lastGroup ? item.group : null;
            lastGroup = item.group;
            return (
              <li key={item.id} role="presentation">
                {header && <div className="px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wider text-muted uppercase">{header}</div>}
                <div
                  id={`palette-${item.id}`}
                  role="option"
                  aria-selected={i === active}
                  onMouseEnter={() => setActive(i)}
                  onClick={item.run}
                  className={cn(
                    'flex h-8 cursor-pointer items-center gap-2.5 rounded-sm px-2 text-[13px] [&_svg]:size-4 [&_svg]:text-muted',
                    i === active && 'bg-surface-raised',
                  )}
                >
                  {item.icon}
                  <span className="min-w-0 flex-1 truncate">{item.label}</span>
                  {item.meta}
                </div>
              </li>
            );
          })}
          {items.length === 0 && <li className="px-2 py-6 text-center text-xs text-muted">{posts.isFetching ? 'Suche…' : 'Keine Treffer'}</li>}
        </ul>
      </div>
    </Dialog>
  );
}
