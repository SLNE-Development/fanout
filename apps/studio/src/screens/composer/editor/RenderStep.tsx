/**
 * The visible render step before publishing an edited video: one render per platform preset, then the upload
 * of each file as the post's media. Shows progress, can be cancelled, explains errors in German.
 */
import { Button } from '@fanout/ui/components/button';
import { Dialog } from '@fanout/ui/components/dialog';
import { Progress } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Spinner } from '@fanout/ui/components/state';
import { CircleCheck, CircleDashed, TriangleAlert, X } from 'lucide-react';
import { useCallback, useRef, useState, type ReactNode } from 'react';
import { isCanceled, PRESET_LABEL, render, type Preset, type Trust } from '../../../lib/engine';
import { HubError, toHubError, type Media, type Platform, type Post } from '../../../lib/hub';
import { rememberLocalMedia } from '../../../lib/media';
import { timelineMs, type Project } from '../../../lib/project';
import { useUploads } from '../../../lib/uploads';
import { hubHasPerTargetMedia, planRenders, presetFor, rememberUploadedRender, uploadedRender } from './publish';
import { resolveProject } from './resolve';
import { projectForPreset, subtitlesAssFor } from './subtitles';

export type PreparedMedia = {
  /** File for the post (all targets when the Hub has one file per post). */
  media: Media;
  /** Channel id → media id, when the Hub stores a file per target. */
  perTarget: Record<string, string> | null;
};

type StepState = 'waiting' | 'running' | 'done' | 'error';
type Step = { id: string; label: string; state: StepState; progress: number; note?: string };
type View = { steps: Step[]; error: HubError | null; uploadId: string | null };

function slug(text: string): string {
  return (
    text
      .toLowerCase()
      .normalize('NFKD')
      .replace(/[^\w\s-]/g, '')
      .trim()
      .replace(/\s+/g, '-')
      .slice(0, 40) || 'video'
  );
}

export function usePublishRender(): {
  prepare: (args: { post: Post; project: Project; trust: Trust; targets: { channelId: string; platform: Platform }[] }) => Promise<PreparedMedia | null>;
  dialog: ReactNode;
  busy: boolean;
} {
  const uploads = useUploads();
  const [view, setView] = useState<View | null>(null);
  const cancelCurrent = useRef<(() => void) | null>(null);
  const canceled = useRef(false);
  const finish = useRef<((r: PreparedMedia | null) => void) | null>(null);

  const patchStep = (id: string, patch: Partial<Step>) =>
    setView((v) => (v ? { ...v, steps: v.steps.map((s) => (s.id === id ? { ...s, ...patch } : s)) } : v));

  const close = useCallback(() => {
    setView(null);
    finish.current?.(null);
    finish.current = null;
  }, []);

  const prepare = useCallback(
    async ({ post, project, trust, targets }: { post: Post; project: Project; trust: Trust; targets: { channelId: string; platform: Platform }[] }) => {
      const perTarget = hubHasPerTargetMedia(post);
      const groups = planRenders(targets, project.canvas, timelineMs(project), perTarget);
      if (groups.length === 0) return null;
      canceled.current = false;
      const steps: Step[] = [
        { id: 'prepare', label: 'Dateien vorbereiten', state: 'running', progress: 0 },
        ...groups.flatMap((g) => [
          { id: `render-${g.preset}`, label: `${PRESET_LABEL[g.preset]}: Video erstellen`, state: 'waiting' as const, progress: 0 },
          { id: `upload-${g.preset}`, label: `${PRESET_LABEL[g.preset]}: hochladen`, state: 'waiting' as const, progress: 0 },
        ]),
      ];
      setView({ steps, error: null, uploadId: null });
      const result = new Promise<PreparedMedia | null>((resolve) => (finish.current = resolve));

      const run = async (): Promise<PreparedMedia> => {
        const resolved = await resolveProject(project, trust);
        patchStep('prepare', { state: 'done', progress: 1 });
        const byPreset = new Map<Preset, Media>();
        for (const g of groups) {
          if (canceled.current) throw new HubError(0, 'canceled', 'Abgebrochen.');
          patchStep(`render-${g.preset}`, { state: 'running' });
          // Subtitles are burned in per platform (e.g. not for YouTube long-form, which gets a caption track);
          // one file shared by several platforms gets them when any of those platforms wants them.
          const presets = targets.filter((t) => g.channelIds.includes(t.channelId)).map((t) => presetFor(t.platform, project.canvas, timelineMs(project)));
          const forPreset = projectForPreset(resolved, presets.length ? presets : [g.preset]);
          const ass = await subtitlesAssFor(forPreset, undefined, trust);
          const job = render.run(forPreset, g.preset, trust, { subtitlesAss: ass }, (p) => patchStep(`render-${g.preset}`, { progress: p.fraction }));
          cancelCurrent.current = job.cancel;
          const out = await job.promise;
          patchStep(`render-${g.preset}`, {
            state: 'done',
            progress: 1,
            note: [out.cached ? 'schon vorhanden' : null, out.warnings.length ? out.warnings.join(' ') : null].filter(Boolean).join(' · ') || undefined,
          });

          patchStep(`upload-${g.preset}`, { state: 'running' });
          const known = uploadedRender(out.hash);
          const existing = [post.media, ...post.targets.map((t) => t.media ?? null)].find((m) => m && m.id === known) ?? null;
          let media: Media;
          if (existing) {
            media = existing;
            patchStep(`upload-${g.preset}`, { state: 'done', progress: 1, note: 'schon hochgeladen' });
          } else {
            const uploadId = crypto.randomUUID();
            setView((v) => (v ? { ...v, uploadId } : v));
            cancelCurrent.current = () => uploads.cancel(uploadId);
            media = await uploads.start<Media>({
              kind: 'media',
              id: uploadId,
              path: out.output,
              note: `Bearbeitete Fassung für ${PRESET_LABEL[g.preset]}`,
              query: {
                filename: `${slug(post.title)}-${g.preset}.mp4`,
                duration_ms: String(out.duration_ms),
                width: String(out.width),
                height: String(out.height),
              },
            });
            rememberUploadedRender(out.hash, media.id);
            rememberLocalMedia(media.id, out.output);
            setView((v) => (v ? { ...v, uploadId: null } : v));
            patchStep(`upload-${g.preset}`, { state: 'done', progress: 1 });
          }
          byPreset.set(g.preset, media);
        }
        const first = byPreset.get(groups[0]!.preset)!;
        const map = perTarget ? Object.fromEntries(groups.flatMap((g) => g.channelIds.map((id) => [id, byPreset.get(g.preset)!.id]))) : null;
        return { media: first, perTarget: map };
      };

      run()
        .then((prepared) => {
          setView(null);
          finish.current?.(prepared);
          finish.current = null;
        })
        .catch((err) => {
          if (canceled.current || isCanceled(err)) return close();
          const error = toHubError(err);
          setView((v) => (v ? { ...v, error, steps: v.steps.map((s) => (s.state === 'running' ? { ...s, state: 'error' } : s)) } : v));
        })
        .finally(() => {
          cancelCurrent.current = null;
        });
      return result;
    },
    [uploads, close],
  );

  const cancel = () => {
    canceled.current = true;
    cancelCurrent.current?.();
    close();
  };

  const uploadItem = view?.uploadId ? uploads.items.find((i) => i.id === view.uploadId) : undefined;
  const icon = (s: StepState) =>
    s === 'done' ? (
      <CircleCheck className="size-4 text-success" aria-hidden="true" />
    ) : s === 'running' ? (
      <Spinner />
    ) : s === 'error' ? (
      <TriangleAlert className="size-4 text-danger" aria-hidden="true" />
    ) : (
      <CircleDashed className="size-4 text-muted" aria-hidden="true" />
    );

  const dialog = (
    <Dialog
      open={!!view}
      onOpenChange={(open) => {
        if (!open) (view?.error ? close : cancel)();
      }}
      title="Bearbeitetes Video wird erstellt"
      description="Für jede Plattform entsteht eine passende Datei, die anschließend hochgeladen wird."
      footer={
        view?.error ? (
          <Button onClick={close}>Schließen</Button>
        ) : (
          <Button onClick={cancel}>
            <X />
            Abbrechen
          </Button>
        )
      }
    >
      <div className="flex flex-col gap-3">
        {view?.steps.map((s) => {
          const progress = s.id.startsWith('upload-') && s.state === 'running' && uploadItem?.total ? uploadItem.sent / uploadItem.total : s.progress;
          return (
            <div key={s.id} className="flex flex-col gap-1.5">
              <div className="flex items-center gap-2 text-sm">
                {icon(s.state)}
                <span className="min-w-0 flex-1">{s.label}</span>
                {s.state === 'running' && <span className="font-mono text-xs text-muted">{Math.round(progress * 100)} %</span>}
              </div>
              {s.state === 'running' && <Progress value={progress * 100} label={s.label} />}
              {s.note && <span className="pl-6 text-micro text-muted">{s.note}</span>}
            </div>
          );
        })}
        {view?.error && (
          <Notice tone="danger">
            <span title={view.error.detail}>{view.error.message}</span>
          </Notice>
        )}
      </div>
    </Dialog>
  );

  return { prepare, dialog, busy: !!view && !view.error };
}
