/**
 * Hashtag recommendations from the team's own results (`GET /api/insights/hashtags`) plus optional topical
 * suggestions from the local AI. One click adds or removes a tag; limits per platform are shown as warnings.
 */
import { Button } from '@fanout/ui/components/button';
import { ToggleChip } from '@fanout/ui/components/chip';
import { Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Spinner } from '@fanout/ui/components/state';
import { cn } from '@fanout/ui/cn';
import { formatCompact, formatNumber, formatRelative, plural } from '@fanout/ui/format';
import { useQuery } from '@tanstack/react-query';
import { ChevronDown, ChevronUp, Sparkles, TrendingUp } from 'lucide-react';
import { useState } from 'react';
import { PlatformIcon, SearchField } from '../../../components/ui';
import { localAi } from '../../../lib/engine';
import { errorMessage, type Platform } from '../../../lib/hub';
import type { Project } from '../../../lib/project';
import { useDebounced } from '../../../lib/useDebounced';
import { enabledTargets, type Draft } from '../draft';
import { insights, isUnsupported, type HashtagStat } from './api';
import { brandVoiceFor, useBrandVoices } from './brandVoice';
import { captionContent, draftPlatforms } from './captions';
import { addTags, editText, hashtagWarnings, normalizeTag, removeTag, tagsIn, textOf, type TagTarget } from './hashtags';
import { isAiUnavailable, LocalAiHint } from './localAiStatus';
import { useTranscript } from './transcript';

const PLATFORM_NAME: Record<Platform, string> = { youtube: 'YouTube', tiktok: 'TikTok', instagram: 'Instagram' };

/** Average views per use – the "reach" a tag brought on average. */
function avgViews(s: HashtagStat): number | null {
  return s.uses > 0 ? Math.round(s.total_views / s.uses) : null;
}

function statLine(s: HashtagStat): string {
  const parts = [`${s.uses}× verwendet`];
  const avg = avgViews(s);
  if (avg !== null) parts.push(`Ø ${formatNumber(avg)} Aufrufe`);
  if (s.avg_engagement_rate !== null) parts.push(`${formatNumber(s.avg_engagement_rate * 100, 1)} % Interaktionen`);
  if (s.score !== null) parts.push(`${formatNumber(s.score, 2)}× so gut wie ein typischer Post`);
  parts.push(`zuletzt ${formatRelative(s.last_used_at)}`);
  return parts.join(' · ');
}

export function HashtagPicker({ draft, update, readOnly, project }: { draft: Draft; update: (fn: (d: Draft) => Draft) => void; readOnly: boolean; project: Project | null }) {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState('');
  const query = useDebounced(q.trim().replace(/^#/, ''), 250);
  const platforms = draftPlatforms(draft);
  const channels = enabledTargets(draft).map((t) => t.channel);
  const [target, setTarget] = useState<TagTarget>('shared');
  const effectiveTarget: TagTarget = draft.perPlatformText ? (target === 'shared' ? platforms[0]! : target) : 'shared';
  const text = textOf(draft, effectiveTarget);
  const present = new Set(tagsIn(text));
  const targetPlatforms = effectiveTarget === 'shared' ? platforms : [effectiveTarget];
  const warnings = hashtagWarnings(targetPlatforms, present.size);

  // Own data: one channel → that channel; one platform → that platform; else everything the user may see.
  const filter = channels.length === 1 ? { channel_id: channels[0]!.id } : platforms.length === 1 ? { platform: platforms[0] } : {};
  const stats = useQuery({
    queryKey: ['insights-hashtags', filter, query],
    queryFn: () => insights.hashtags({ ...filter, q: query || undefined, limit: 30 }),
    enabled: open,
    staleTime: 5 * 60_000,
    retry: (n, err) => !isUnsupported(err) && n < 1,
  });

  const voices = useBrandVoices();
  const transcript = useTranscript(draft.media?.id ?? null, project);
  const [aiTags, setAiTags] = useState<string[] | null>(null);
  const [aiBusy, setAiBusy] = useState(false);
  const [aiError, setAiError] = useState<unknown>(null);

  const suggest = async () => {
    setAiBusy(true);
    setAiError(null);
    try {
      const platform = targetPlatforms.includes('instagram') ? 'instagram' : (targetPlatforms[0] ?? 'instagram');
      const c = await localAi.caption(platform, {
        content: captionContent({ title: draft.title, description: draft.description, segments: transcript.segments }),
        brand_voice: brandVoiceFor(voices, channels.map((c) => c.id)) || null,
        hashtags: 12,
      });
      setAiTags([...new Set(c.hashtags.map(normalizeTag).filter((t): t is string => !!t))]);
    } catch (err) {
      setAiError(err);
    } finally {
      setAiBusy(false);
    }
  };

  const toggle = (tag: string) => {
    const on = present.has(tag.toLowerCase());
    update((d) => editText(d, effectiveTarget, (t) => (on ? removeTag(t, tag) : addTags(t, [tag]))));
  };

  const addAll = (tags: string[]) => update((d) => editText(d, effectiveTarget, (t) => addTags(t, tags)));

  const known = new Map((stats.data?.tags ?? []).map((s) => [s.tag.toLowerCase(), s]));
  const unsupported = stats.isError && isUnsupported(stats.error);

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2">
        <button
          type="button"
          className="flex cursor-pointer items-center gap-1.5 border-0 bg-transparent p-0 text-ui font-semibold text-text"
          aria-expanded={open}
          onClick={() => setOpen((o) => !o)}
        >
          <TrendingUp className="size-3.5 text-muted" aria-hidden="true" />
          Hashtag-Empfehlungen
          {open ? <ChevronUp className="size-3.5" aria-hidden="true" /> : <ChevronDown className="size-3.5" aria-hidden="true" />}
        </button>
        <span className="text-xs text-muted">aus euren bisherigen Ergebnissen</span>
        <span className="ml-auto font-mono text-xs text-muted">{plural(present.size, 'Hashtag', 'Hashtags')} im Text</span>
      </div>

      {warnings.map((w) => (
        <Notice key={w.platform} tone={w.hard ? 'danger' : 'warning'} className="text-xs">
          <span className="inline-flex items-center gap-1.5">
            <PlatformIcon platform={w.platform} /> {w.text}
          </span>
        </Notice>
      ))}

      {open && (
        <div className="flex flex-col gap-2.5 rounded-sm border border-line p-2.5">
          <div className="flex flex-wrap items-center gap-2">
            <SearchField value={q} onChange={setQ} placeholder="Hashtag suchen…" label="Hashtags suchen" className="min-w-[180px] flex-1" />
            {draft.perPlatformText && platforms.length > 1 && (
              <Segmented
                name="hashtag-target"
                label="Text, in den Hashtags eingefügt werden"
                value={effectiveTarget as Platform}
                onChange={(p) => setTarget(p)}
                options={platforms.map((p) => ({ value: p, label: PLATFORM_NAME[p] }))}
              />
            )}
          </div>

          {stats.isPending && (
            <p className="flex items-center gap-2 text-xs text-muted">
              <Spinner /> Wird geladen…
            </p>
          )}
          {unsupported && <p className="text-xs text-muted">Dieser Hub wertet Hashtags noch nicht aus – Vorschläge der lokalen KI gehen trotzdem.</p>}
          {stats.isError && !unsupported && <Notice tone="danger" className="text-xs">{errorMessage(stats.error)}</Notice>}
          {stats.data && (
            <>
              {stats.data.note && <p className="text-xs text-muted">{stats.data.note}</p>}
              {stats.data.tags.length === 0 ? (
                <p className="text-xs text-muted">{query ? `Keine eigenen Hashtags mit „${query}“.` : 'Noch keine Hashtags in veröffentlichten Posts.'}</p>
              ) : (
                <ul className="flex flex-col" aria-label="Eigene Hashtags">
                  {stats.data.tags.map((s) => {
                    const on = present.has(s.tag.toLowerCase());
                    const avg = avgViews(s);
                    return (
                      <li key={s.tag} className="flex items-center gap-2 border-b border-line py-1 last:border-b-0">
                        <ToggleChip pressed={on} disabled={readOnly} onClick={() => toggle(s.tag)} title={on ? 'Aus dem Text entfernen' : 'In den Text einfügen'}>
                          {s.tag}
                        </ToggleChip>
                        <span className="min-w-0 flex-1 truncate text-xs text-muted" title={statLine(s)}>
                          {s.uses}× · {avg !== null ? `Ø ${formatCompact(avg)} Aufrufe` : 'noch ohne Zahlen'}
                        </span>
                        {s.score !== null && (
                          <span
                            className={cn('font-mono text-xs', s.score >= 1.1 ? 'text-success' : s.score < 0.9 ? 'text-muted' : 'text-text')}
                            title="Wirkung im Vergleich zu einem typischen Post des Kanals (1,0 = typisch)"
                          >
                            {formatNumber(s.score, 2)}×
                          </span>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
              {stats.data.sample_size > 0 && <p className="text-micro text-muted">Grundlage: {plural(stats.data.sample_size, 'veröffentlichter Post', 'veröffentlichte Posts')}.</p>}
            </>
          )}

          <div className="flex flex-col gap-1.5 border-t border-line pt-2.5">
            <div className="flex items-center gap-2">
              <span className="text-xs font-semibold">Passend zum Inhalt</span>
              <span className="text-xs text-muted">von der lokalen KI</span>
              <Button size="sm" className="ml-auto" disabled={aiBusy || readOnly} onClick={() => void suggest()}>
                {aiBusy ? <Spinner /> : <Sparkles aria-hidden="true" />}
                {aiTags ? 'Neu vorschlagen' : 'Vorschlagen'}
              </Button>
            </div>
            {!!aiError && (isAiUnavailable(aiError) ? <LocalAiHint compact message={errorMessage(aiError)} /> : <Notice tone="danger" className="text-xs">{errorMessage(aiError)}</Notice>)}
            {aiTags && aiTags.length === 0 && <p className="text-xs text-muted">Keine Vorschläge – mehr Text oder ein Transkript hilft.</p>}
            {aiTags && aiTags.length > 0 && (
              <>
                <div className="flex flex-wrap gap-1.5">
                  {aiTags.map((tag) => {
                    const s = known.get(tag.toLowerCase());
                    return (
                      <ToggleChip
                        key={tag}
                        pressed={present.has(tag.toLowerCase())}
                        disabled={readOnly}
                        onClick={() => toggle(tag)}
                        title={s ? `Schon genutzt: ${statLine(s)}` : 'Noch nie verwendet'}
                      >
                        {tag}
                        {!s && <span className="text-micro text-muted">neu</span>}
                      </ToggleChip>
                    );
                  })}
                </div>
                {!readOnly && aiTags.some((t) => !present.has(t.toLowerCase())) && (
                  <Button size="sm" variant="ghost" className="self-start" onClick={() => addAll(aiTags)}>
                    Alle einfügen
                  </Button>
                )}
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
