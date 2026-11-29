/**
 * "Shorts aus diesem Video": listens to the long video (local transcription), looks at loudness and cuts,
 * lets the local AI pick the strongest 15–60 s parts with a hook and a reason, previews each one in 9:16 and
 * creates a new draft post with a ready 9:16 project for the one you pick.
 */
import { Button } from '@fanout/ui/components/button';
import { Dialog } from '@fanout/ui/components/dialog';
import { Progress, Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { formatNumber } from '@fanout/ui/format';
import { Check, Clapperboard, Pause, Play, Scissors } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { formatTimecode } from '../../../lib/format';
import { isCanceled, media as engineMedia, type Analysis, type Highlight } from '../../../lib/engine';
import { errorMessage, hub, type Media, type Post } from '../../../lib/hub';
import { invalidatePosts } from '../../../lib/query';
import { useRouter } from '../../../lib/router';
import { rememberSaved } from '../editor/persistence';
import { playableSrc, resolveSource } from '../editor/resolve';
import { integrations } from './integrations';
import { isAiUnavailable, LocalAiHint, useLocalAiStatus } from './localAiStatus';
import { buildShortProject, findHighlights, highlightSegments, shortTitle } from './shorts';
import { segmentsFromTranscript, useTranscript } from './transcript';
import { TranscriptStatus } from './TranscriptStatus';

/** Videos shorter than this are already short. */
export const LONG_VIDEO_MS = 90_000;

type Step = 'idle' | 'analyse' | 'transcribe' | 'highlights' | 'done';

const STEP_LABEL: Record<Exclude<Step, 'idle' | 'done'>, string> = {
  analyse: 'Lautstärke und Schnitte werden angesehen',
  transcribe: 'Gesprochenes wird erkannt',
  highlights: 'Die lokale KI sucht die stärksten Stellen',
};

function RangePreview({ src, highlight, playing, onToggle }: { src: string | null; highlight: Highlight; playing: boolean; onToggle: () => void }) {
  const ref = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const v = ref.current;
    if (!v) return;
    if (playing) {
      v.currentTime = highlight.start_ms / 1000;
      void v.play().catch(() => undefined);
    } else v.pause();
  }, [playing, highlight.start_ms]);
  return (
    <div className="relative aspect-[9/16] w-28 shrink-0 overflow-hidden rounded-sm border border-line bg-black">
      {src && (
        <video
          ref={ref}
          src={`${src}#t=${highlight.start_ms / 1000}`}
          preload="metadata"
          playsInline
          className="absolute inset-0 size-full object-cover"
          onTimeUpdate={(e) => {
            if (e.currentTarget.currentTime * 1000 >= highlight.end_ms) {
              e.currentTarget.pause();
              if (playing) onToggle();
            }
          }}
        />
      )}
      <button
        type="button"
        onClick={onToggle}
        aria-label={playing ? 'Vorschau anhalten' : 'Vorschau abspielen'}
        className="absolute inset-0 grid cursor-pointer place-items-center border-0 bg-transparent text-white opacity-80 hover:opacity-100"
      >
        {playing ? <Pause className="size-6 drop-shadow" /> : <Play className="size-6 drop-shadow" />}
      </button>
    </div>
  );
}

export function ShortsFinder({ post, media, channelIds, onClose }: { post: Post; media: Media; channelIds: string[]; onClose: () => void }) {
  const { toast, fail } = useToast();
  const { navigate } = useRouter();
  const ai = useLocalAiStatus();
  const transcript = useTranscript(media.id, null);
  const [step, setStep] = useState<Step>('idle');
  const [progress, setProgress] = useState(0);
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  const [highlights, setHighlights] = useState<Highlight[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [length, setLength] = useState<'short' | 'medium' | 'long'>('medium');
  const [playing, setPlaying] = useState<number | null>(null);
  const [src, setSrc] = useState<string | null>(null);
  const [creating, setCreating] = useState<number | null>(null);
  const [created, setCreated] = useState<Record<number, string>>({});
  const cancelRef = useRef<() => void>(() => {});
  const hooks = integrations();

  useEffect(() => {
    void playableSrc({ kind: 'media', id: media.id }, 'trusted')
      .then(setSrc)
      .catch(() => setSrc(null));
  }, [media.id]);

  const range = length === 'short' ? { min_ms: 15_000, max_ms: 30_000 } : length === 'medium' ? { min_ms: 20_000, max_ms: 45_000 } : { min_ms: 30_000, max_ms: 60_000 };

  const run = async () => {
    setError(null);
    setHighlights(null);
    let cancelled = false;
    try {
      const path = await resolveSource({ kind: 'media', id: media.id }, 'trusted');
      let a = analysis;
      if (!a) {
        setStep('analyse');
        setProgress(0);
        const job = engineMedia.analyze(path, 'trusted', (p) => setProgress(p.fraction));
        cancelRef.current = () => {
          cancelled = true;
          job.cancel();
        };
        a = await job.promise.catch((err) => {
          if (isCanceled(err)) throw err;
          return null; // Without analysis the transcript alone still works.
        });
        setAnalysis(a);
      }
      if (cancelled) return;
      let t = transcript.transcript;
      if (!t) {
        setStep('transcribe');
        cancelRef.current = () => {
          cancelled = true;
          transcript.cancel();
        };
        t = await transcript.run();
        if (!t) {
          setStep('idle');
          return;
        }
      }
      if (cancelled) return;
      setStep('highlights');
      setProgress(0);
      cancelRef.current = () => {
        cancelled = true;
      };
      const segs = highlightSegments(segmentsFromTranscript(t), a?.energy ?? null, a?.scenes ?? []);
      const found = await findHighlights(segs, { count: 6, ...range }, (done, total) => setProgress(total ? done / total : 0));
      if (cancelled) return;
      setHighlights(found);
      setStep('done');
    } catch (err) {
      if (!isCanceled(err)) setError(err);
      setStep(highlights ? 'done' : 'idle');
    }
  };

  const createShort = async (i: number) => {
    const h = highlights?.[i];
    if (!h) return;
    setCreating(i);
    try {
      const info = analysis?.info.video;
      const build = await buildShortProject({
        source: { kind: 'media', id: media.id },
        srcW: info?.display_width ?? media.width,
        srcH: info?.display_height ?? media.height,
        fps: info?.fps ?? null,
        highlight: h,
        transcript: transcript.transcript,
        channelIds,
        trust: 'trusted',
      });
      const draft = await hub.createPost({
        title: shortTitle(h.hook, post.title),
        description: '',
        campaign: post.campaign,
        media_id: media.id,
        targets: [],
        project: build.project,
      });
      // Hubs without project storage: keep it on this computer until they can.
      rememberSaved(draft, build.project, 'trusted');
      invalidatePosts();
      setCreated((c) => ({ ...c, [i]: draft.id }));
      const notes = [
        build.reframed === 'auto' ? 'automatisch auf das Motiv zugeschnitten' : build.reframed === 'center' ? 'mittig auf 9:16 zugeschnitten' : null,
        build.subtitles === 'burned' ? 'Untertitel eingebrannt' : build.subtitles === 'added' ? 'Untertitel angelegt (noch nicht eingebrannt)' : null,
      ].filter(Boolean);
      toast({
        tone: 'success',
        title: 'Short als Entwurf angelegt',
        description: notes.join(' · ') || undefined,
        duration: 10_000,
        action: { label: 'Öffnen', onClick: () => void navigate({ name: 'composer', postId: draft.id }) },
      });
    } catch (err) {
      fail('Short konnte nicht angelegt werden', err);
    } finally {
      setCreating(null);
    }
  };

  const busy = step === 'analyse' || step === 'transcribe' || step === 'highlights';
  const aiError = !!error && isAiUnavailable(error);

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title="Shorts aus diesem Video"
      className="max-h-[90vh] w-[760px]"
      description="Findet die stärksten 15–60 Sekunden im langen Video und legt sie als neue Entwürfe im Hochformat an. Alles läuft auf diesem Computer."
      footer={
        <>
          {busy && (
            <Button onClick={() => cancelRef.current()}>
              Abbrechen
            </Button>
          )}
          <Button onClick={onClose}>Schließen</Button>
          <Button variant="primary" onClick={() => void run()} disabled={busy || ai.state !== 'ready'}>
            {busy ? <Spinner /> : <Scissors aria-hidden="true" />}
            {highlights ? 'Neu suchen' : 'Stellen finden'}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3.5">
        {ai.state === 'missing' && <LocalAiHint message={ai.message} detail={ai.detail} onRetry={ai.recheck} />}
        {aiError && ai.state === 'ready' && <LocalAiHint message={errorMessage(error)} onRetry={ai.recheck} />}
        <div className="flex flex-wrap items-center gap-3">
          <span className="text-ui font-semibold">Länge</span>
          <Segmented
            name="short-length"
            label="Länge der Shorts"
            value={length}
            onChange={setLength}
            options={[
              { value: 'short', label: '15–30 s' },
              { value: 'medium', label: '20–45 s' },
              { value: 'long', label: '30–60 s' },
            ]}
          />
        </div>
        <TranscriptStatus t={transcript} hasVideo optional={false} />
        {busy && step !== 'transcribe' && (
          <div className="flex flex-col gap-1 text-xs text-muted">
            {STEP_LABEL[step]}…
            <Progress value={progress * 100} label={STEP_LABEL[step]} />
          </div>
        )}
        {!!error && !aiError && <Notice tone="danger">{errorMessage(error)}</Notice>}
        <p className="text-micro text-muted">
          {hooks.autoReframe ? 'Neue Shorts werden automatisch auf das Motiv zugeschnitten' : 'Neue Shorts werden mittig auf 9:16 zugeschnitten (im Editor anpassbar)'}
          {' · '}
          {hooks.defaultSubtitleStyle ? 'Untertitel werden im Standard-Stil eingebrannt.' : 'Untertitel werden angelegt; einbrennen lässt sich im Editor.'}
        </p>

        {highlights && highlights.length === 0 && <p className="text-xs text-muted">Keine passenden Stellen gefunden. Eine andere Länge probieren?</p>}
        {highlights && highlights.length > 0 && (
          <ol className="flex flex-col gap-2.5" aria-label="Vorschläge">
            {highlights.map((h, i) => (
              <li key={`${h.start_ms}-${h.end_ms}`} className="flex gap-3 rounded-sm border border-line p-2.5">
                <RangePreview src={src} highlight={h} playing={playing === i} onToggle={() => setPlaying((p) => (p === i ? null : i))} />
                <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                  <div className="flex items-center gap-2 text-xs">
                    <span className="font-semibold">#{i + 1}</span>
                    <span className="font-mono text-muted">
                      {formatTimecode(h.start_ms)} – {formatTimecode(h.end_ms)} · {formatNumber((h.end_ms - h.start_ms) / 1000, 0)} s
                    </span>
                    <span className={cn('ml-auto font-mono', h.score >= 0.7 ? 'text-success' : 'text-muted')} title="Einschätzung der lokalen KI (0–100)">
                      {Math.round(h.score * 100)}
                    </span>
                  </div>
                  <p className="text-ui font-semibold">„{h.hook}“</p>
                  <p className="text-xs text-muted">{h.reason}</p>
                  <div className="mt-auto flex justify-end gap-1.5">
                    {created[i] ? (
                      <Button size="sm" onClick={() => void navigate({ name: 'composer', postId: created[i]! })}>
                        <Check aria-hidden="true" />
                        Entwurf öffnen
                      </Button>
                    ) : (
                      <Button size="sm" variant="primary" onClick={() => void createShort(i)} disabled={creating !== null}>
                        {creating === i ? <Spinner /> : <Clapperboard aria-hidden="true" />}
                        Als Short anlegen
                      </Button>
                    )}
                  </div>
                </div>
              </li>
            ))}
          </ol>
        )}
      </div>
    </Dialog>
  );
}
