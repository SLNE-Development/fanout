/**
 * "Mit lokaler KI vorschlagen" in the composer's text section: titles, descriptions and captions per platform
 * from the spoken text, the title and the brand voice – several variants, each editable and insertable on its
 * own, regenerated per platform. Everything runs against the local AI server (crates/localai).
 */
import { Button } from '@fanout/ui/components/button';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input, Textarea } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { formatNumber } from '@fanout/ui/format';
import { Check, RefreshCw, Sparkles } from 'lucide-react';
import { useId, useRef, useState } from 'react';
import { PlatformIcon, SwitchField } from '../../../components/ui';
import { TITLE_LIMIT } from '../../../lib/constants';
import { localAi, type Chapter } from '../../../lib/engine';
import { errorMessage, type Platform } from '../../../lib/hub';
import type { Project } from '../../../lib/project';
import { enabledTargets, type Draft } from '../draft';
import { brandVoiceFor, useBrandVoices } from './brandVoice';
import { applyText, applyTitle, captionContent, cleanChapters, draftPlatforms, fullText, limitInfo, MIN_CHAPTERS, titleOk, youtubeDescription } from './captions';
import { isAiUnavailable, LocalAiHint, useLocalAiStatus } from './localAiStatus';
import { useTranscript } from './transcript';
import { TranscriptStatus } from './TranscriptStatus';

const PLATFORM_NAME: Record<Platform, string> = { youtube: 'YouTube', tiktok: 'TikTok', instagram: 'Instagram' };
const TEXT_LABEL: Record<Platform, string> = { youtube: 'Beschreibung', tiktok: 'Caption', instagram: 'Caption' };

type Variant = { id: string; title: string | null; text: string };
type PlatformResult = { running: boolean; variants: Variant[]; error: unknown };

export function CaptionAssistantButton({ draft, update, project }: { draft: Draft; update: (fn: (d: Draft) => Draft) => void; project: Project | null }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button onClick={() => setOpen(true)} title="Vorschläge entstehen auf diesem Computer (lokale KI)">
        <Sparkles aria-hidden="true" />
        Mit lokaler KI vorschlagen
      </Button>
      {open && <CaptionAssistant draft={draft} update={update} project={project} onClose={() => setOpen(false)} />}
    </>
  );
}

function CaptionAssistant({
  draft,
  update,
  project,
  onClose,
}: {
  draft: Draft;
  update: (fn: (d: Draft) => Draft) => void;
  project: Project | null;
  onClose: () => void;
}) {
  const ids = { topic: useId(), voice: useId() };
  const { toast } = useToast();
  const ai = useLocalAiStatus();
  const voices = useBrandVoices();
  const channelIds = enabledTargets(draft).map((t) => t.channel.id);
  const [voice, setVoice] = useState(() => brandVoiceFor(voices, channelIds));
  const [topic, setTopic] = useState('');
  const [count, setCount] = useState<'1' | '2' | '3'>('2');
  const [withChapters, setWithChapters] = useState(true);
  const platforms = draftPlatforms(draft);
  const transcript = useTranscript(draft.media?.id ?? null, project);
  const [results, setResults] = useState<Partial<Record<Platform, PlatformResult>>>({});
  const [titles, setTitles] = useState<string[]>([]);
  const [chapters, setChapters] = useState<Chapter[] | null>(null);
  const [aiDown, setAiDown] = useState<{ message: string; detail?: string } | null>(null);
  // Bumped on close/restart so late answers of an abandoned run are ignored.
  const generation = useRef(0);
  // Chapters of the current run (undefined = not asked yet), shared by variants and "Neu vorschlagen".
  const chapterCache = useRef<Chapter[] | null | undefined>(undefined);
  const busy = Object.values(results).some((r) => r?.running);
  const durationMs = draft.media?.duration_ms ?? null;
  const chaptersPossible = !!transcript.segments && platforms.includes('youtube') && (durationMs ?? 0) >= MIN_CHAPTERS * 10_000;

  const content = () => captionContent({ title: draft.title, description: draft.description, segments: transcript.segments });

  const handleError = (err: unknown) => {
    if (isAiUnavailable(err)) {
      setAiDown({ message: errorMessage(err), detail: (err as { detail?: string }).detail });
      ai.recheck();
    }
  };

  const loadChapters = async (gen: number): Promise<Chapter[] | null> => {
    if (!withChapters || !chaptersPossible || !transcript.segments) return null;
    if (chapterCache.current !== undefined) return chapterCache.current;
    try {
      const raw = await localAi.chapters(transcript.segments);
      const clean = cleanChapters(raw, durationMs);
      const usable = clean.length >= MIN_CHAPTERS ? clean : null;
      if (gen === generation.current) {
        chapterCache.current = usable;
        setChapters(usable);
      }
      return usable;
    } catch (err) {
      handleError(err);
      return null;
    }
  };

  const generatePlatform = async (platform: Platform, gen: number) => {
    setResults((r) => ({ ...r, [platform]: { running: true, variants: r[platform]?.variants ?? [], error: null } }));
    const n = Number(count);
    const variants: Variant[] = [];
    try {
      const body = content();
      const chapterList = platform === 'youtube' ? await loadChapters(gen) : null;
      for (let i = 0; i < n; i++) {
        const c = await localAi.caption(platform, { content: body, topic: topic.trim() || null, brand_voice: voice.trim() || null });
        if (gen !== generation.current) return;
        const text = platform === 'youtube' ? youtubeDescription(c, chapterList) : fullText(c);
        // Identical answers are not a second variant.
        if (!variants.some((v) => v.text === text)) variants.push({ id: crypto.randomUUID(), title: c.title, text });
        setResults((r) => ({ ...r, [platform]: { running: i < n - 1, variants: [...variants], error: null } }));
      }
      if (platform === 'youtube') {
        const extra = await localAi.titleVariants('youtube', body, 5, voice.trim() || undefined).catch(() => [] as string[]);
        if (gen !== generation.current) return;
        const all = [...variants.map((v) => v.title ?? ''), ...extra].map((t) => t.trim()).filter(titleOk);
        setTitles([...new Set(all)]);
      }
      setResults((r) => ({ ...r, [platform]: { running: false, variants, error: null } }));
    } catch (err) {
      if (gen !== generation.current) return;
      handleError(err);
      setResults((r) => ({ ...r, [platform]: { running: false, variants, error: err } }));
    }
  };

  const generateAll = async () => {
    const gen = ++generation.current;
    setAiDown(null);
    setChapters(null);
    chapterCache.current = undefined;
    // The local server answers one request at a time, so platforms run one after another.
    for (const p of platforms) {
      await generatePlatform(p, gen);
      if (gen !== generation.current) return;
    }
  };

  const regenerate = (p: Platform) => void generatePlatform(p, generation.current);

  const close = () => {
    generation.current++;
    onClose();
  };

  const insertTitle = (title: string) => {
    update((d) => applyTitle(d, title));
    toast({ tone: 'success', title: 'Titel übernommen' });
  };

  const insertText = (platform: Platform, text: string, shared: boolean) => {
    update((d) => applyText(d, platform, text, shared));
    toast({
      tone: 'success',
      title: shared ? 'Text übernommen' : `Text für ${PLATFORM_NAME[platform]} übernommen`,
      description: shared ? undefined : 'Die anderen Plattformen behalten ihren Text („Text pro Plattform anpassen“ ist jetzt an).',
    });
  };

  const editVariant = (platform: Platform, id: string, text: string) =>
    setResults((r) => {
      const cur = r[platform];
      if (!cur) return r;
      return { ...r, [platform]: { ...cur, variants: cur.variants.map((v) => (v.id === id ? { ...v, text } : v)) } };
    });

  const singlePlatform = platforms.length === 1;
  const hasResults = Object.keys(results).length > 0;

  return (
    <Dialog
      open
      side
      className="w-[560px]"
      onOpenChange={(o) => !o && close()}
      title="Texte vorschlagen"
      description="Die lokale KI schreibt Vorschläge aus dem gesprochenen Text, dem Titel und deiner Markenstimme. Nichts wird übernommen, bevor du es auswählst."
      footer={
        <>
          <Button onClick={close}>Schließen</Button>
          <Button variant="primary" onClick={() => void generateAll()} disabled={busy || ai.state !== 'ready' || transcript.running}>
            {busy ? <Spinner /> : <Sparkles aria-hidden="true" />}
            {hasResults ? 'Alle neu vorschlagen' : 'Vorschläge erstellen'}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {ai.state === 'missing' && <LocalAiHint message={ai.message} detail={ai.detail} onRetry={ai.recheck} />}
        {ai.state === 'ready' && aiDown && <LocalAiHint message={aiDown.message} detail={aiDown.detail} onRetry={ai.recheck} />}
        {ai.state === 'checking' && (
          <p className="flex items-center gap-2 text-xs text-muted">
            <Spinner /> Lokale KI wird gesucht…
          </p>
        )}

        <section className="flex flex-col gap-3" aria-label="Grundlage">
          <TranscriptStatus t={transcript} hasVideo={!!draft.media} />
          <Field label="Thema (optional)" htmlFor={ids.topic} help="Worum geht es? Hilft, wenn im Video wenig gesprochen wird.">
            <Input id={ids.topic} value={topic} onChange={(e) => setTopic(e.target.value)} placeholder="z. B. Winter-Kollektion, Behind the Scenes" />
          </Field>
          <Field label="Markenstimme" htmlFor={ids.voice} help="Gilt für diese Vorschläge. Dauerhaft festlegen unter Einstellungen → Medien & lokale KI.">
            <Textarea id={ids.voice} rows={2} value={voice} onChange={(e) => setVoice(e.target.value)} placeholder="z. B. locker, per du, wenige Emojis, keine Fachbegriffe" />
          </Field>
          <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
            <div className="flex items-center gap-2 text-ui">
              <span className="font-semibold">Varianten</span>
              <Segmented
                name="caption-variants"
                label="Anzahl Varianten"
                value={count}
                onChange={setCount}
                options={[
                  { value: '1', label: '1' },
                  { value: '2', label: '2' },
                  { value: '3', label: '3' },
                ]}
              />
            </div>
            {platforms.includes('youtube') && (
              <SwitchField
                label="Kapitel für YouTube"
                checked={withChapters && chaptersPossible}
                disabled={!chaptersPossible}
                onChange={(v) => {
                  setWithChapters(v);
                  setChapters(null);
                  chapterCache.current = undefined;
                }}
                help={chaptersPossible ? undefined : 'braucht gesprochenen Text und mindestens 30 Sekunden Video'}
              />
            )}
          </div>
        </section>

        {platforms.map((p) => {
          const r = results[p];
          if (!r) return null;
          return (
            <section key={p} className="flex flex-col gap-2.5 border-t border-line pt-3.5" aria-label={PLATFORM_NAME[p]}>
              <div className="flex items-center gap-2">
                <PlatformIcon platform={p} label />
                <span className="text-ui font-semibold">{TEXT_LABEL[p]}</span>
                {r.running && <Spinner />}
                <Button size="sm" variant="ghost" className="ml-auto" disabled={r.running || ai.state !== 'ready'} onClick={() => regenerate(p)}>
                  <RefreshCw aria-hidden="true" />
                  Neu vorschlagen
                </Button>
              </div>
              {p === 'youtube' && titles.length > 0 && (
                <div className="flex flex-col gap-1.5">
                  <span className="text-xs font-semibold">Titel</span>
                  {titles.map((t) => (
                    <div key={t} className="flex items-center gap-2 rounded-sm border border-line px-2.5 py-1.5 text-ui">
                      <span className="min-w-0 flex-1">{t}</span>
                      <span className="font-mono text-micro text-muted">
                        {t.length}/{TITLE_LIMIT}
                      </span>
                      <Button size="sm" onClick={() => insertTitle(t)} disabled={draft.title === t}>
                        <Check aria-hidden="true" />
                        {draft.title === t ? 'Übernommen' : 'Übernehmen'}
                      </Button>
                    </div>
                  ))}
                </div>
              )}
              {p === 'youtube' && withChapters && chaptersPossible && !r.running && r.variants.length > 0 && !chapters && (
                <p className="text-xs text-muted">Keine brauchbaren Kapitel gefunden (YouTube braucht mindestens drei, je mindestens 10 Sekunden lang).</p>
              )}
              {r.variants.map((v, i) => {
                const lim = limitInfo(p, v.text);
                return (
                  <div key={v.id} className="flex flex-col gap-1.5 rounded-sm border border-line p-2.5">
                    <div className="flex items-center gap-2 text-xs">
                      <span className="font-semibold">Variante {i + 1}</span>
                      <span className={cn('ml-auto font-mono text-muted', lim.over && 'font-semibold text-danger')}>
                        {formatNumber(lim.length)} / {formatNumber(lim.limit)}
                      </span>
                    </div>
                    <Textarea
                      rows={p === 'youtube' ? 8 : 5}
                      value={v.text}
                      aria-label={`${TEXT_LABEL[p]} Variante ${i + 1}`}
                      aria-invalid={lim.over || undefined}
                      onChange={(e) => editVariant(p, v.id, e.target.value)}
                    />
                    <div className="flex flex-wrap justify-end gap-1.5">
                      {singlePlatform || !draft.perPlatformText ? (
                        <>
                          {!singlePlatform && (
                            <Button size="sm" onClick={() => insertText(p, v.text, false)} disabled={lim.over} title="Nur diese Plattform bekommt den Text">
                              Nur für {PLATFORM_NAME[p]}
                            </Button>
                          )}
                          <Button size="sm" variant="primary" onClick={() => insertText(p, v.text, true)} disabled={lim.over}>
                            <Check aria-hidden="true" />
                            {singlePlatform ? 'Übernehmen' : 'Für alle übernehmen'}
                          </Button>
                        </>
                      ) : (
                        <Button size="sm" variant="primary" onClick={() => insertText(p, v.text, false)} disabled={lim.over}>
                          <Check aria-hidden="true" />
                          Für {PLATFORM_NAME[p]} übernehmen
                        </Button>
                      )}
                    </div>
                  </div>
                );
              })}
              {!!r.error && !isAiUnavailable(r.error) && <Notice tone="danger">{errorMessage(r.error)}</Notice>}
            </section>
          );
        })}
        {!hasResults && ai.state === 'ready' && (
          <p className="text-xs text-muted">
            Für {platforms.map((p) => PLATFORM_NAME[p]).join(', ')} – je nach Computer dauert ein Vorschlag einige Sekunden bis eine Minute.
          </p>
        )}
      </div>
    </Dialog>
  );
}
