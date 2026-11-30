/**
 * Local command catalog for the command palette. Each command is plain data (id, group, title, keywords,
 * run), so commands from the Hub's catalog (`GET /api/commands`, later `lib/commands.ts`) can be merged in
 * with the same shape.
 */
import { formatDate } from '@fanout/ui/format';
import { CalendarDays, CalendarRange, ChartLine, Clapperboard, Cpu, FileText, Hash, LayoutGrid, Library, Lightbulb, ListTodo, MessagesSquare, Moon, Plus, Repeat, TrendingUp, User } from 'lucide-react';
import type { ReactNode } from 'react';
import { isoDate } from '../lib/format';
import type { Channel, Me } from '../lib/hub';
import { canAnywhere } from '../lib/permissions';
import type { Route } from '../lib/router';
import { PlatformIcon } from './ui';

export type PaletteCommand = {
  id: string;
  group: string;
  title: string;
  /** Extra words that should find the command (synonyms, English terms). */
  keywords?: string;
  icon: ReactNode;
  run: () => void;
};

type Context = {
  me: Me;
  channels: Channel[];
  navigate: (route: Route) => void;
  newPost: () => void;
  query: string;
};

/** "12.12.", "12.12.2026" or "2026-12-12" → a date (for "Kalender: Woche vom …"). */
function parseDateQuery(query: string): Date | null {
  const q = query.trim();
  const de = /^(\d{1,2})\.(\d{1,2})\.?(\d{2,4})?$/.exec(q);
  if (de) {
    const now = new Date();
    const year = de[3] ? (de[3].length === 2 ? 2000 + Number(de[3]) : Number(de[3])) : now.getFullYear();
    const d = new Date(year, Number(de[2]) - 1, Number(de[1]));
    return d.getDate() === Number(de[1]) ? d : null;
  }
  const iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(q);
  if (iso) return new Date(Number(iso[1]), Number(iso[2]) - 1, Number(iso[3]));
  return null;
}

export function localCommands({ me, channels, navigate, newPost, query }: Context): PaletteCommand[] {
  const today = new Date();
  const inDays = (n: number) => {
    const d = new Date(today);
    d.setDate(d.getDate() + n);
    return isoDate(d);
  };
  const list: PaletteCommand[] = [];
  const canCreate = canAnywhere(me, 'post.create');

  if (canCreate) {
    list.push(
      { id: 'a-new-post', group: 'Aktionen', title: 'Neuer Post – Video auswählen', keywords: 'upload hochladen entwurf', icon: <Plus />, run: newPost },
      { id: 'a-make-video', group: 'Aktionen', title: 'Video aus Clips erstellen', keywords: 'musik schnitt automatisch mach mir ein video', icon: <Clapperboard />, run: () => navigate({ name: 'make-video' }) },
      {
        id: 'a-new-template',
        group: 'Aktionen',
        title: 'Neue Text-Vorlage',
        keywords: 'template baustein',
        icon: <FileText />,
        run: () => navigate({ name: 'settings', section: 'templates', create: true }),
      },
      {
        id: 'a-new-hashtags',
        group: 'Aktionen',
        title: 'Neues Hashtag-Set',
        keywords: 'tags',
        icon: <Hash />,
        run: () => navigate({ name: 'settings', section: 'hashtags', create: true }),
      },
    );
  }

  const day = parseDateQuery(query);
  if (day) {
    list.push({
      id: 'c-date',
      group: 'Kalender',
      title: `Kalender: Woche vom ${formatDate(day)}`,
      keywords: query,
      icon: <CalendarRange />,
      run: () => navigate({ name: 'calendar', date: isoDate(day) }),
    });
  }
  list.push(
    { id: 'c-today', group: 'Kalender', title: 'Kalender: diese Woche', keywords: 'heute today', icon: <CalendarDays />, run: () => navigate({ name: 'calendar', date: inDays(0) }) },
    { id: 'c-next', group: 'Kalender', title: 'Kalender: nächste Woche', keywords: 'next', icon: <CalendarRange />, run: () => navigate({ name: 'calendar', date: inDays(7) }) },
    { id: 'c-prev', group: 'Kalender', title: 'Kalender: letzte Woche', keywords: 'vorherige previous', icon: <CalendarRange />, run: () => navigate({ name: 'calendar', date: inDays(-7) }) },
  );

  for (const c of channels) {
    list.push({
      id: `f-${c.id}`,
      group: 'Filter',
      title: `Bibliothek: nur ${c.display_name}`,
      keywords: `kanal filter ${c.platform}`,
      icon: <PlatformIcon platform={c.platform} />,
      run: () => navigate({ name: 'library', channelId: c.id }),
    });
  }

  list.push({ id: 'p-lib', group: 'Seiten', title: 'Bibliothek', keywords: 'posts library', icon: <LayoutGrid />, run: () => navigate({ name: 'library' }) });
  list.push({ id: 'p-cal', group: 'Seiten', title: 'Kalender', keywords: 'calendar planung', icon: <CalendarDays />, run: () => navigate({ name: 'calendar' }) });
  if (canAnywhere(me, 'analytics.view'))
    list.push({ id: 'p-ana', group: 'Seiten', title: 'Analytics', keywords: 'statistik zahlen aufrufe', icon: <ChartLine />, run: () => navigate({ name: 'analytics' }) });
  list.push({ id: 'p-series', group: 'Seiten', title: 'Serien', keywords: 'wiederkehrend format folge rhythmus series', icon: <Repeat />, run: () => navigate({ name: 'series' }) });
  if (canAnywhere(me, 'comment.view'))
    list.push({ id: 'p-inbox', group: 'Seiten', title: 'Kommentare', keywords: 'inbox antworten community kommentar stimmung', icon: <MessagesSquare />, run: () => navigate({ name: 'inbox' }) });
  if (canAnywhere(me, 'trend.view'))
    list.push({ id: 'p-trends', group: 'Seiten', title: 'Trend-Radar', keywords: 'trends themen hashtags beliebt', icon: <TrendingUp />, run: () => navigate({ name: 'trends', tab: 'trends' }) });
  list.push({ id: 'p-ideas', group: 'Seiten', title: 'Ideen', keywords: 'idee sammlung notizen', icon: <Lightbulb />, run: () => navigate({ name: 'trends', tab: 'ideas' }) });
  list.push({ id: 'p-tasks', group: 'Seiten', title: 'Zu erledigen', keywords: 'aufgaben community youtube von hand manuell', icon: <ListTodo />, run: () => navigate({ name: 'tasks' }) });
  if (canAnywhere(me, 'asset.view'))
    list.push({ id: 'p-ass', group: 'Seiten', title: 'Assets', keywords: 'musik bilder dateien', icon: <Library />, run: () => navigate({ name: 'assets' }) });
  list.push(
    { id: 's-account', group: 'Einstellungen', title: 'Einstellungen: Konto & Hub', keywords: 'abmelden berechtigungen update', icon: <User />, run: () => navigate({ name: 'settings', section: 'account' }) },
    { id: 's-appearance', group: 'Einstellungen', title: 'Einstellungen: Darstellung', keywords: 'theme hell dunkel', icon: <Moon />, run: () => navigate({ name: 'settings', section: 'appearance' }) },
    { id: 's-media', group: 'Einstellungen', title: 'Einstellungen: Medien & lokale KI', keywords: 'ffmpeg whisper ollama ki spracherkennung ordner', icon: <Cpu />, run: () => navigate({ name: 'settings', section: 'media' }) },
    { id: 's-templates', group: 'Einstellungen', title: 'Einstellungen: Text-Vorlagen', keywords: 'templates', icon: <FileText />, run: () => navigate({ name: 'settings', section: 'templates' }) },
    { id: 's-hashtags', group: 'Einstellungen', title: 'Einstellungen: Hashtag-Sets', keywords: 'tags', icon: <Hash />, run: () => navigate({ name: 'settings', section: 'hashtags' }) },
  );
  return list;
}

/** Commands whose title or keywords contain every word of the query. */
export function filterCommands(commands: PaletteCommand[], query: string): PaletteCommand[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return commands.filter((c) => c.group !== 'Filter');
  return commands.filter((c) => {
    const hay = `${c.title} ${c.keywords ?? ''}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}
