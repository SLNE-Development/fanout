/**
 * Title & thumbnail A/B tests on a published YouTube video (H3: `/api/ab-tests`). Create a test with 2–3
 * variants (titles from the local AI, thumbnails from the thumbnail editor), pick rotation and duration,
 * follow the per-variant numbers and the winner. The method's limits are stated plainly.
 */
import { Badge, type BadgeTone } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Input } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { formatDateTime, formatNumber, plural } from '@fanout/ui/format';
import { useQuery } from '@tanstack/react-query';
import { FlaskConical, ImagePlus, Plus, Sparkles, Trophy, X } from 'lucide-react';
import { useState } from 'react';
import { ChannelLabel } from '../../../components/ui';
import { localAi } from '../../../lib/engine';
import { errorMessage, hub, type Me, type Post, type Target } from '../../../lib/hub';
import { cachedBlobUrl } from '../../../lib/media';
import { queryClient } from '../../../lib/query';
import { AB_LIMITS, abTestProblems, abTests, abTestUnits, isUnsupported, type AbTest, type AbTestStatus } from './api';
import { brandVoiceFor, useBrandVoices } from './brandVoice';
import { isAiUnavailable, LocalAiHint } from './localAiStatus';
import { ThumbnailStudio } from './thumbnail/ThumbnailStudio';

const STATUS: Record<AbTestStatus, { label: string; tone: BadgeTone }> = {
  planned: { label: 'Geplant', tone: 'accent' },
  running: { label: 'Läuft', tone: 'success' },
  finished: { label: 'Beendet', tone: 'muted' },
  cancelled: { label: 'Abgebrochen', tone: 'warning' },
  failed: { label: 'Fehlgeschlagen', tone: 'danger' },
};

const ROTATIONS = [
  { value: '60', label: 'jede Stunde' },
  { value: '120', label: 'alle 2 Stunden' },
  { value: '180', label: 'alle 3 Stunden' },
  { value: '360', label: 'alle 6 Stunden' },
  { value: '720', label: 'alle 12 Stunden' },
  { value: '1440', label: 'einmal am Tag' },
];
const DURATIONS = [
  { value: '24', label: '1 Tag' },
  { value: '72', label: '3 Tage' },
  { value: '168', label: '7 Tage' },
  { value: '336', label: '14 Tage' },
];

const abKey = (postId: string) => ['ab-tests', postId] as const;

function canManage(me: Me, channelId: string): boolean {
  const perm = 'abtest.manage';
  return me.permissions.includes(perm) || !!me.channel_permissions[channelId]?.includes(perm);
}

export function MethodNote() {
  return (
    <Notice className="text-xs" title="So wird getestet">
      Fanout wechselt Titel bzw. Thumbnail des veröffentlichten Videos im festen Rhythmus und zählt die Aufrufe je Zeitfenster. Am Ende gewinnt die
      Variante mit den meisten Aufrufen pro Stunde – als klarer Sieger nur mit mindestens 5 % Vorsprung, sonst bleibt Variante 1. Grenzen: Der öffentliche
      Aufrufzähler hinkt bei neuen Videos hinterher und ist gerundet, die Zeitfenster liegen zu unterschiedlichen Tageszeiten, und Klickrate oder
      Wiedergabezeit fließen nicht ein (YouTubes eigener Test in YouTube Studio berücksichtigt sie). Das Ergebnis ist ein Hinweis, kein Beweis.
    </Notice>
  );
}

function VariantThumb({ mediaId }: { mediaId: string }) {
  const src = useQuery({ queryKey: ['media-blob', mediaId], queryFn: () => cachedBlobUrl(hub.mediaContentPath(mediaId)), staleTime: Infinity });
  return src.data ? <img src={src.data} alt="" className="aspect-video w-24 shrink-0 rounded-sm border border-line object-cover" /> : <div className="aspect-video w-24 shrink-0 rounded-sm bg-surface-sunken" />;
}

function TestStatus({ test, manage }: { test: AbTest; manage: boolean }) {
  const confirm = useConfirm();
  const { toast, fail } = useToast();
  const [cancelling, setCancelling] = useState(false);
  const best = Math.max(0, ...test.variants.map((v) => v.views_per_hour ?? 0));
  const s = STATUS[test.status];

  const cancel = async () => {
    const ok = await confirm({
      title: 'Test abbrechen?',
      description: test.status === 'running' ? 'Das Video bekommt wieder Variante 1. Die bisherigen Zahlen bleiben sichtbar.' : 'Der geplante Test startet nicht.',
      confirmLabel: 'Test abbrechen',
      danger: true,
    });
    if (!ok) return;
    setCancelling(true);
    try {
      await abTests.cancel(test.id);
      void queryClient.invalidateQueries({ queryKey: abKey(test.post_id) });
      toast({ tone: 'success', title: 'Test abgebrochen' });
    } catch (err) {
      fail('Abbrechen fehlgeschlagen', err);
    } finally {
      setCancelling(false);
    }
  };

  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <Badge tone={s.tone}>{s.label}</Badge>
        <span className="text-muted">
          {formatDateTime(test.start_at)} – {formatDateTime(test.ends_at)} · Wechsel {ROTATIONS.find((r) => Number(r.value) === test.rotation_minutes)?.label ?? `alle ${test.rotation_minutes} min`}
        </span>
        {manage && (test.status === 'running' || test.status === 'planned') && (
          <Button size="sm" variant="danger" className="ml-auto" onClick={() => void cancel()} disabled={cancelling}>
            {cancelling ? <Spinner /> : <X aria-hidden="true" />}
            Abbrechen
          </Button>
        )}
      </div>
      {test.error && <Notice tone="danger">{test.error}</Notice>}
      {test.status === 'finished' && (
        <Notice tone={test.clear_winner ? 'success' : 'info'}>
          {test.clear_winner && test.winner_variant
            ? `Variante ${test.winner_variant} hat gewonnen und bleibt jetzt live.`
            : 'Kein klarer Sieger (weniger als 5 % Vorsprung) – Variante 1 ist wieder live.'}
        </Notice>
      )}
      <ul className="flex flex-col gap-1.5">
        {test.variants.map((v) => {
          const share = best > 0 && v.views_per_hour !== null ? v.views_per_hour / best : 0;
          const winner = test.winner_variant === v.position && test.status === 'finished';
          return (
            <li key={v.position} className={cn('flex items-center gap-2.5 rounded-sm border border-line p-2', test.current_variant === v.position && test.status === 'running' && 'border-primary')}>
              <span className="w-5 shrink-0 text-center font-mono text-xs font-semibold">{v.position}</span>
              {v.thumbnail_media_id && <VariantThumb mediaId={v.thumbnail_media_id} />}
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="truncate text-ui">{v.title ?? 'Gleicher Titel'}</span>
                <div className="h-1 overflow-hidden rounded-full bg-line" aria-hidden="true">
                  <div className={cn('h-full rounded-full', winner ? 'bg-success' : 'bg-primary')} style={{ width: `${Math.round(share * 100)}%` }} />
                </div>
                <span className="text-micro text-muted">
                  {v.views_per_hour !== null ? `${formatNumber(v.views_per_hour, 1)} Aufrufe pro Stunde` : 'noch keine Zahlen'} · {formatNumber(v.views)} Aufrufe in{' '}
                  {formatNumber(v.hours, 1)} h · {plural(v.windows, 'Zeitfenster', 'Zeitfenster')}
                </span>
              </div>
              {winner && <Trophy className="size-4 shrink-0 text-success" aria-label="Sieger" />}
              {test.current_variant === v.position && test.status === 'running' && <Badge tone="accent">gerade live</Badge>}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

type VariantDraft = { title: string; thumb: { mediaId: string; src: string } | null };

function NewTest({ post, target, onDone }: { post: Post; target: Target; onDone: () => void }) {
  const { toast, fail } = useToast();
  const voices = useBrandVoices();
  const currentTitle = (target.options as { title?: string }).title?.trim() || post.title;
  const [what, setWhat] = useState<'title' | 'thumbnail' | 'both'>('title');
  const [variants, setVariants] = useState<VariantDraft[]>([
    { title: currentTitle, thumb: null },
    { title: '', thumb: null },
  ]);
  const [rotation, setRotation] = useState('180');
  const [duration, setDuration] = useState('168');
  const [aiBusy, setAiBusy] = useState(false);
  const [aiError, setAiError] = useState<unknown>(null);
  const [studioFor, setStudioFor] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const withTitle = what !== 'thumbnail';
  const withThumb = what !== 'title';

  const input = {
    variants: variants.map((v) => ({ title: withTitle ? v.title.trim() : undefined, thumbnail_media_id: withThumb ? v.thumb?.mediaId : undefined })),
    rotation_minutes: Number(rotation),
    duration_hours: Number(duration),
  };
  const problems = abTestProblems(input);
  const units = abTestUnits(input.rotation_minutes, input.duration_hours);

  const suggestTitles = async () => {
    setAiBusy(true);
    setAiError(null);
    try {
      const content = [`Titel: ${currentTitle}`, post.description && `Beschreibung: ${post.description}`].filter(Boolean).join('\n\n');
      const ideas = (await localAi.titleVariants('youtube', content, 5, brandVoiceFor(voices, [target.channel.id]) || undefined)).filter(
        (t) => t.trim().toLowerCase() !== currentTitle.toLowerCase(),
      );
      setVariants((vs) => {
        const pool = [...ideas];
        return vs.map((v, i) => (i > 0 && !v.title.trim() && pool.length ? { ...v, title: pool.shift()! } : v));
      });
      if (ideas.length === 0) toast({ tone: 'info', title: 'Keine neuen Titel gefunden' });
    } catch (err) {
      setAiError(err);
    } finally {
      setAiBusy(false);
    }
  };

  const start = async () => {
    setSaving(true);
    try {
      await abTests.create({
        target_id: target.id,
        variants: input.variants.map((v) => ({ ...(v.title ? { title: v.title } : {}), ...(v.thumbnail_media_id ? { thumbnail_media_id: v.thumbnail_media_id } : {}) })),
        rotation_minutes: input.rotation_minutes,
        duration_hours: input.duration_hours,
      });
      void queryClient.invalidateQueries({ queryKey: abKey(post.id) });
      toast({ tone: 'success', title: 'A/B-Test angelegt', description: 'Variante 1 bleibt live, bis der Test startet.' });
      onDone();
    } catch (err) {
      fail('Test konnte nicht angelegt werden', err);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-ui font-semibold">Was wird getestet?</span>
        <Segmented
          name={`ab-what-${target.id}`}
          label="Was wird getestet"
          value={what}
          onChange={setWhat}
          options={[
            { value: 'title', label: 'Titel' },
            { value: 'thumbnail', label: 'Thumbnail' },
            { value: 'both', label: 'Beides' },
          ]}
        />
        {withTitle && (
          <Button size="sm" className="ml-auto" onClick={() => void suggestTitles()} disabled={aiBusy}>
            {aiBusy ? <Spinner /> : <Sparkles aria-hidden="true" />}
            Titel vorschlagen
          </Button>
        )}
      </div>
      {!!aiError && (isAiUnavailable(aiError) ? <LocalAiHint compact message={errorMessage(aiError)} /> : <Notice tone="danger">{errorMessage(aiError)}</Notice>)}

      <ol className="flex flex-col gap-2">
        {variants.map((v, i) => (
          <li key={i} className="flex items-center gap-2 rounded-sm border border-line p-2">
            <span className="w-5 shrink-0 text-center font-mono text-xs font-semibold">{i + 1}</span>
            {withThumb &&
              (v.thumb ? (
                <button type="button" className="cursor-pointer border-0 bg-transparent p-0" onClick={() => setStudioFor(i)} title="Thumbnail ändern">
                  <img src={v.thumb.src} alt={`Thumbnail Variante ${i + 1}`} className="aspect-video w-24 rounded-sm border border-line object-cover" />
                </button>
              ) : (
                <Button size="sm" onClick={() => setStudioFor(i)}>
                  <ImagePlus aria-hidden="true" />
                  Thumbnail
                </Button>
              ))}
            {withTitle ? (
              <Input
                value={v.title}
                aria-label={`Titel Variante ${i + 1}`}
                placeholder={i === 0 ? 'Aktueller Titel' : 'Anderer Titel'}
                maxLength={AB_LIMITS.titleMax + 20}
                aria-invalid={v.title.length > AB_LIMITS.titleMax || undefined}
                onChange={(e) => setVariants((vs) => vs.map((x, j) => (j === i ? { ...x, title: e.target.value } : x)))}
              />
            ) : (
              <span className="flex-1 text-xs text-muted">{i === 0 ? 'Titel bleibt gleich' : ''}</span>
            )}
            {withTitle && <span className={cn('shrink-0 font-mono text-micro text-muted', v.title.length > AB_LIMITS.titleMax && 'text-danger')}>{v.title.length}/{AB_LIMITS.titleMax}</span>}
            {variants.length > AB_LIMITS.minVariants && (
              <Button size="icon-sm" variant="ghost" aria-label={`Variante ${i + 1} entfernen`} onClick={() => setVariants((vs) => vs.filter((_, j) => j !== i))}>
                <X />
              </Button>
            )}
          </li>
        ))}
      </ol>
      {variants.length < AB_LIMITS.maxVariants && (
        <Button size="sm" variant="ghost" className="self-start" onClick={() => setVariants((vs) => [...vs, { title: '', thumb: null }])}>
          <Plus aria-hidden="true" />
          Dritte Variante
        </Button>
      )}

      <div className="grid grid-cols-2 gap-3">
        <label className="flex flex-col gap-1 text-xs">
          <span className="font-semibold">Wechsel</span>
          <Select aria-label="Wechsel" value={rotation} onChange={setRotation} options={ROTATIONS} />
        </label>
        <label className="flex flex-col gap-1 text-xs">
          <span className="font-semibold">Laufzeit</span>
          <Select aria-label="Laufzeit" value={duration} onChange={setDuration} options={DURATIONS} />
        </label>
      </div>
      <p className="text-micro text-muted" title={`etwa ${formatNumber(units.total)} Einheiten insgesamt, ${formatNumber(units.perDay)} pro Tag; Tagesbudget aller Tests ${formatNumber(AB_LIMITS.dailyBudget)}`}>
        Jeder Wechsel verbraucht einen Teil des täglichen YouTube-Kontingents. Bei zu vielen gleichzeitigen Tests lehnt der Hub neue ab oder verschiebt Wechsel.
      </p>
      {problems.length > 0 && (
        <ul className="list-disc pl-5 text-xs text-warning">
          {problems.map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
      )}
      <MethodNote />
      <div className="flex justify-end gap-2">
        <Button onClick={onDone}>Abbrechen</Button>
        <Button variant="primary" onClick={() => void start()} disabled={problems.length > 0 || saving}>
          {saving ? <Spinner /> : <FlaskConical aria-hidden="true" />}
          Test starten
        </Button>
      </div>

      {studioFor !== null && post.media && (
        <ThumbnailStudio
          open
          onClose={() => setStudioFor(null)}
          mediaId={post.media.id}
          durationMs={post.media.duration_ms}
          title={variants[studioFor]?.title || currentTitle}
          exportLabel={`Für Variante ${studioFor + 1} verwenden`}
          onExport={async (r) => {
            const src = await cachedBlobUrl(hub.mediaContentPath(r.media.id)).catch(() => '');
            const index = studioFor;
            setVariants((vs) => vs.map((x, j) => (j === index ? { ...x, thumb: { mediaId: r.media.id, src } } : x)));
          }}
        />
      )}
    </div>
  );
}

/** A/B tests of a post's published YouTube targets; renders nothing when there are none. */
export function AbTestsBlock({ post, me }: { post: Post; me: Me }) {
  const targets = post.targets.filter((t) => t.channel.platform === 'youtube' && t.status === 'published' && t.remote_id);
  const tests = useQuery({
    queryKey: abKey(post.id),
    queryFn: () => abTests.list({ post_id: post.id }),
    enabled: targets.length > 0,
    retry: (n, err) => !isUnsupported(err) && n < 1,
    refetchInterval: (q) => (q.state.data?.some((t) => t.status === 'running' || t.status === 'planned') ? 60_000 : false),
  });
  const [creating, setCreating] = useState<string | null>(null);
  if (targets.length === 0) return null;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <FlaskConical className="size-4 text-muted" aria-hidden="true" />
        <span className="text-ui font-semibold">Titel- & Thumbnail-Test</span>
        <span className="text-xs text-muted">nur YouTube, nach dem Veröffentlichen</span>
      </div>
      {tests.isPending && <Spinner label="Tests werden geladen" />}
      {tests.isError &&
        (isUnsupported(tests.error) ? (
          <p className="text-xs text-muted">Dieser Hub kann noch keine A/B-Tests durchführen.</p>
        ) : (
          <Notice tone="danger">{errorMessage(tests.error)}</Notice>
        ))}
      {tests.data &&
        targets.map((t) => {
          const list = tests.data.filter((x) => x.target_id === t.id).sort((a, b) => b.created_at.localeCompare(a.created_at));
          const active = list.find((x) => x.status === 'running' || x.status === 'planned');
          const latest = active ?? list[0];
          const manage = canManage(me, t.channel.id);
          return (
            <div key={t.id} className="flex flex-col gap-2.5 rounded-sm border border-line p-3">
              {targets.length > 1 && <ChannelLabel channel={t.channel} />}
              {latest && <TestStatus test={latest} manage={manage} />}
              {!active && creating !== t.id && manage && (
                <Button className="self-start" onClick={() => setCreating(t.id)}>
                  <FlaskConical aria-hidden="true" />
                  {latest ? 'Neuen Test anlegen' : 'Test anlegen'}
                </Button>
              )}
              {!active && !manage && !latest && <p className="text-xs text-muted">Zum Anlegen von Tests fehlt dir die Berechtigung.</p>}
              {creating === t.id && <NewTest post={post} target={t} onDone={() => setCreating(null)} />}
            </div>
          );
        })}
    </div>
  );
}
