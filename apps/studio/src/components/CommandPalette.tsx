import { Dialog } from '@base-ui/react/dialog';
import { Kbd } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { FileText, Search } from 'lucide-react';
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { hub } from '../lib/hub';
import { useNewPost } from '../lib/newPost';
import { keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useDebounced } from '../lib/useDebounced';
import { filterCommands, localCommands, type PaletteCommand } from './paletteCommands';
import { StatusBadge } from './ui';

type Item = PaletteCommand & { meta?: ReactNode };

/** Ctrl+K: jump to pages, run actions or open posts by title. */
export function CommandPalette({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const { navigate } = useRouter();
  const { me } = useSession();
  const newPost = useNewPost();
  const q = useDebounced(query.trim(), 200);
  const debouncing = q !== query.trim();

  const posts = useQuery({
    queryKey: keys.posts({ q }),
    queryFn: () => hub.posts({ q }),
    enabled: open && q.length >= 2,
    placeholderData: undefined,
  });
  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels, enabled: open });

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
    const commands = localCommands({
      me,
      channels: channels.data ?? [],
      navigate: (r) => void navigate(r),
      newPost: () => void newPost(),
      query,
    }).map((c) => ({ ...c, run: close(c.run) }));
    const postItems: Item[] =
      q.length >= 2
        ? (posts.data ?? []).slice(0, 8).map((p) => ({
            id: `post-${p.id}`,
            group: 'Posts',
            title: p.title || 'Ohne Titel',
            icon: <FileText />,
            meta: <StatusBadge status={p.status} />,
            run: close(() => void navigate({ name: 'composer', postId: p.id })),
          }))
        : [];
    return [...filterCommands(commands, query), ...postItems];
  }, [me, channels.data, navigate, newPost, onOpenChange, posts.data, q, query]);

  useEffect(() => setActive((a) => Math.min(a, Math.max(0, items.length - 1))), [items.length]);

  // Keep the highlighted entry visible while moving with the arrow keys.
  const activeId = items[active]?.id;
  useEffect(() => {
    if (activeId) document.getElementById(`palette-${activeId}`)?.scrollIntoView({ block: 'nearest' });
  }, [activeId]);

  const searching = q.length >= 2 && (debouncing || posts.isFetching);
  let lastGroup = '';
  return (
    <Dialog.Root open={open} onOpenChange={(o) => onOpenChange(o)}>
      <Dialog.Portal>
        <Dialog.Backdrop className="fixed inset-0 z-40 bg-scrim" />
        <Dialog.Popup className="fixed top-[16%] left-1/2 z-50 flex w-[560px] max-w-[calc(100vw-32px)] -translate-x-1/2 flex-col overflow-hidden rounded-lg bg-surface text-text shadow-overlay outline-none">
          <Dialog.Title className="sr-only">Suchen</Dialog.Title>
          <div className="flex items-center gap-2 border-b border-line px-3">
            <Search aria-hidden="true" className="size-4 text-muted" />
            <input
              autoFocus
              role="combobox"
              aria-expanded="true"
              aria-controls="palette-list"
              aria-activedescendant={activeId ? `palette-${activeId}` : undefined}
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
              className="h-11 flex-1 border-0 bg-transparent text-[14px] text-text outline-none placeholder:text-muted"
            />
            <Kbd>Esc</Kbd>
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
                    onMouseMove={() => i !== active && setActive(i)}
                    onClick={item.run}
                    className={cn('flex h-8 cursor-pointer items-center gap-2.5 rounded-sm px-2 text-[13px] [&_svg]:size-4 [&_svg]:text-muted', i === active && 'bg-surface-raised')}
                  >
                    {item.icon}
                    <span className="min-w-0 flex-1 truncate">{item.title}</span>
                    {item.meta}
                  </div>
                </li>
              );
            })}
            {searching && (
              <li role="presentation" className="px-2 py-2 text-xs text-muted">
                Suche Posts…
              </li>
            )}
            {items.length === 0 && !searching && <li className="px-2 py-6 text-center text-xs text-muted">Keine Treffer</li>}
          </ul>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
