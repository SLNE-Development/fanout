/**
 * "Aus Clips erstellen": pick clips, choose a direction (style, length, platform), optionally describe the
 * video – Fanout analyses the clips, picks the best moments, writes music, cuts to the beat and creates a
 * draft post (optionally submitted for review). Steps and progress are shown; everything can be cancelled.
 */
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Field, Textarea } from '@fanout/ui/components/input';
import { Progress, Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { Spinner } from '@fanout/ui/components/state';
import { Slider } from '@fanout/ui/components/slider';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { open } from '@tauri-apps/plugin-dialog';
import { Check, CircleDashed, Clapperboard, Film, FolderOpen, Library, Minus, Square, Trash2, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Main } from '../../components/Shell';
import { SwitchField } from '../../components/ui';
import { VIDEO_EXTENSIONS } from '../../lib/constants';
import { render as engineRender, settings as engineSettings, type Job } from '../../lib/engine';
import { errorMessage, hub } from '../../lib/hub';
import { fileName } from '../../lib/media';
import { useMediaUpload } from '../../lib/newPost';
import { invalidatePosts } from '../../lib/query';
import { useRouter } from '../../lib/router';
import { PRESET_LABEL, presetName, synth } from '../../lib/synth';
import { useUploads } from '../../lib/uploads';
import { AssetPicker, type PickedFile } from '../composer/editor/AssetPicker';
import { rememberSong, saveToLibrary } from '../composer/editor/music/shared';
import { rememberSaved } from '../composer/editor/persistence';
import { resolveProject } from '../composer/editor/resolve';
import './extras';
import { DIRECTION, STEP_LABEL, runMakeVideo, type Direction, type MakeVideoInput, type StepId, type StepState } from './pipeline';

type PostStep = 'library' | 'render' | 'upload' | 'post';
const POST_LABEL: Record<PostStep, string> = {
  library: 'Musik in der Bibliothek speichern',
  render: 'Video erstellen',
  upload: 'Video hochladen',
  post: 'Entwurf anlegen',
};
type Row = { id: StepId | PostStep; label: string; state: StepState; fraction?: number; note?: string };

const PIPELINE_STEPS: StepId[] = ['analyse', 'select', 'music', 'cut', 'extras', 'sound', 'project'];

class Stop extends Error {}

export function MakeVideo() {
  const { navigate } = useRouter();
  const { toast, fail } = useToast();
  const uploads = useUploads();
  const uploadMedia = useMediaUpload();
  const presets = useQuery({ queryKey: ['synth', 'presets'], queryFn: synth.presets, staleTime: Infinity });
  const [clips, setClips] = useState<PickedFile[]>([]);
  const [picking, setPicking] = useState(false);
  const [style, setStyle] = useState('auto');
  const [direction, setDirection] = useState<Direction>('reels');
  const [seconds, setSeconds] = useState(DIRECTION.reels.seconds);
  const [prompt, setPrompt] = useState('');
  const [soundDesign, setSoundDesign] = useState(false);
  const [subtitles, setSubtitles] = useState(true);
  const [renderVideo, setRenderVideo] = useState(true);
  const [submit, setSubmit] = useState(false);
  const [rows, setRows] = useState<Row[] | null>(null);
  // The progress card appears below the form – bring it into view when a run starts.
  const progressRef = useRef<HTMLElement>(null);
  const showsProgress = rows !== null;
  useEffect(() => {
    if (showsProgress) progressRef.current?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  }, [showsProgress]);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const cancelled = useRef(false);
  const jobs = useRef(new Set<Job<unknown>>());

  const addLocal = async () => {
    const picked = await open({ multiple: true, directory: false, filters: [{ name: 'Video', extensions: VIDEO_EXTENSIONS }] });
    const paths = Array.isArray(picked) ? picked : typeof picked === 'string' ? [picked] : [];
    const added: PickedFile[] = [];
    for (const path of paths) {
      try {
        await engineSettings.allowFile(path);
        added.push({ source: { kind: 'path', path }, name: fileName(path), duration_ms: null, width: null, height: null });
      } catch (err) {
        fail(`„${fileName(path)}“ kann nicht verwendet werden`, err);
      }
    }
    setClips((c) => [...c, ...added.filter((a) => !c.some((x) => JSON.stringify(x.source) === JSON.stringify(a.source)))]);
  };

  const step = (id: Row['id'], state: StepState, fraction?: number, note?: string) =>
    setRows((rs) => rs?.map((r) => (r.id === id ? { ...r, state, fraction, note: note ?? (state === 'running' ? r.note : note) } : r)) ?? null);

  const cancel = () => {
    cancelled.current = true;
    jobs.current.forEach((j) => j.cancel());
  };

  const start = async () => {
    cancelled.current = false;
    setError(null);
    setRunning(true);
    const postSteps: PostStep[] = ['library', ...(renderVideo ? (['render', 'upload'] as const) : []), 'post'];
    setRows([
      ...PIPELINE_STEPS.map((id) => ({ id, label: STEP_LABEL[id], state: 'pending' as const })),
      ...postSteps.map((id) => ({ id, label: POST_LABEL[id], state: 'pending' as const })),
    ]);
    const input: MakeVideoInput = { clips: clips.map((c) => ({ source: c.source, name: c.name })), style, targetSeconds: seconds, direction, prompt, soundDesign, subtitles, trust: 'trusted' };
    const check = () => {
      if (cancelled.current) throw new Stop();
    };
    try {
      const result = await runMakeVideo(input, {
        onStep: (id, state, fraction, note) => step(id, state, fraction, note),
        onJob: (job) => {
          jobs.current.add(job);
          void job.promise.finally(() => jobs.current.delete(job)).catch(() => undefined);
        },
        isCancelled: () => cancelled.current,
      });
      let project = result.project;
      const presetId = style === 'auto' ? null : style;
      const title = prompt.trim().split('\n')[0]?.slice(0, 90) || `Video aus ${clips.length} Clips`;

      // Music into the library (shared with the team); keeps the local file when that is not possible.
      check();
      step('library', 'running');
      const musicTitle = `${result.song.title} – ${title}`.slice(0, 80);
      try {
        const asset = await saveToLibrary(uploads, result.music.path, musicTitle, result.music.duration_ms, presetId);
        const musicId = project.audio?.[0]?.id ?? null;
        project = { ...project, audio: (project.audio ?? []).map((a) => (a.id === musicId ? { ...a, source: { kind: 'asset', id: asset.id } } : a)) };
        rememberSong([musicId ?? '', `asset:${asset.id}`], { text: result.song.text, preset: presetId, grid: result.music.grid, path: result.music.path, title: result.song.title });
        step('library', 'done');
      } catch {
        rememberSong([project.audio?.[0]?.id ?? '', `path:${result.music.path}`], { text: result.song.text, preset: presetId, grid: result.music.grid, path: result.music.path, title: result.song.title });
        step('library', 'skipped', 1, 'Nur auf diesem Computer');
      }

      let mediaId: string | null = null;
      if (renderVideo) {
        check();
        step('render', 'running', 0);
        const resolved = await resolveProject(project, 'trusted');
        const job = engineRender.run(resolved, DIRECTION[direction].preset, 'trusted', {}, (p) => step('render', 'running', p.fraction));
        jobs.current.add(job as Job<unknown>);
        const out = await job.promise.finally(() => jobs.current.delete(job as Job<unknown>));
        step('render', 'done');
        check();
        step('upload', 'running');
        const media = await uploadMedia(out.output, { note: 'Video aus Clips' });
        mediaId = media.id;
        step('upload', 'done');
      }

      check();
      step('post', 'running');
      let post = await hub.createPost({ title, description: prompt.trim(), media_id: mediaId, targets: [], project });
      rememberSaved(post, project, 'trusted');
      if (submit) {
        post = await hub.submitPost(post.id).catch((err) => {
          toast({ tone: 'info', title: 'Entwurf angelegt, aber nicht eingereicht', description: errorMessage(err) });
          return post;
        });
      }
      invalidatePosts();
      step('post', 'done');
      toast({ tone: 'success', title: submit ? 'Video erstellt und zur Freigabe eingereicht' : 'Video als Entwurf erstellt', description: `„${post.title}“` });
      await navigate({ name: 'composer', postId: post.id }, { force: true });
    } catch (err) {
      const stopped = err instanceof Stop || cancelled.current || (err as { code?: string })?.code === 'canceled';
      setRows((rs) => rs?.map((r) => (r.state === 'running' ? { ...r, state: 'failed' } : r)) ?? null);
      setError(stopped ? 'Abgebrochen.' : errorMessage(err));
    } finally {
      setRunning(false);
    }
  };

  const presetOptions = [
    { value: 'auto', label: 'Automatisch (nach Beschreibung)' },
    ...(presets.data ?? []).map((p) => ({ value: p.id, label: presetName(p) })),
  ];
  const done = rows?.filter((r) => r.state === 'done' || r.state === 'skipped').length ?? 0;
  const overall = rows ? (done + (rows.find((r) => r.state === 'running')?.fraction ?? 0)) / rows.length : 0;

  return (
    <Main label="Aus Clips erstellen" className="flex justify-center">
      <div className="flex w-full max-w-[760px] flex-col gap-4">
        <div className="flex items-center gap-2">
          <Clapperboard className="size-5 text-primary" aria-hidden="true" />
          <h1 className="text-title font-semibold">Video aus Clips erstellen</h1>
        </div>
        <p className="text-ui text-muted">
          Wähle ein paar Clips. Fanout sucht die besten Stellen, erzeugt passende Musik, schneidet im Takt und legt einen Entwurf an, den du danach im Editor
          verfeinern kannst. Alles läuft auf diesem Computer.
        </p>

        <Card>
          <CardHeader
            title="Clips"
            meta={clips.length ? `${clips.length} ausgewählt` : undefined}
            actions={
              <>
                <Button size="sm" onClick={() => void addLocal()} disabled={running}>
                  <FolderOpen />
                  Vom Computer
                </Button>
                <Button size="sm" onClick={() => setPicking(true)} disabled={running}>
                  <Library />
                  Aus der Bibliothek
                </Button>
              </>
            }
          />
          <CardBody className="flex flex-col gap-1">
            {clips.length === 0 && <p className="py-3 text-center text-xs text-muted">Noch keine Clips – mindestens einer, besser drei bis zehn.</p>}
            {clips.map((c, i) => (
              <div key={i} className="flex items-center gap-2 rounded-sm px-1 py-1 text-ui hover:bg-surface-raised">
                <Film className="size-3.5 text-muted" aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate">{c.name}</span>
                <Button size="icon-sm" variant="ghost" aria-label={`${c.name} entfernen`} disabled={running} onClick={() => setClips((l) => l.filter((_, j) => j !== i))}>
                  <Trash2 />
                </Button>
              </div>
            ))}
          </CardBody>
        </Card>

        <Card>
          <CardHeader title="Richtung" />
          <CardBody className="flex flex-col gap-3">
            <Field label="Wofür?">
              <Segmented
                name="make-direction"
                label="Plattform"
                value={direction}
                onChange={(d) => {
                  setDirection(d);
                  setSeconds(DIRECTION[d].seconds);
                }}
                options={(Object.keys(DIRECTION) as Direction[]).map((d) => ({ value: d, label: DIRECTION[d].label }))}
              />
            </Field>
            <Field label="Stil der Musik">
              <Select value={style} onChange={setStyle} options={presetOptions} aria-label="Stil" disabled={running} />
              {style !== 'auto' && PRESET_LABEL[style] && <span className="text-micro text-muted">{PRESET_LABEL[style].hint}</span>}
            </Field>
            <Field label={`Länge: ${seconds} s`}>
              <Slider value={seconds} min={10} max={direction === 'youtube' ? 300 : 90} step={5} onChange={setSeconds} aria-label="Länge" valueText={(v) => `${v} Sekunden`} disabled={running} />
            </Field>
            <Field label="Beschreibung (optional)" help="Wird zum Titel des Entwurfs und hilft bei der Wahl der Musik, z. B. „Wanderung in den Alpen, ruhig“.">
              <Textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} rows={2} disabled={running} />
            </Field>
            <SwitchField label="Soundeffekte an den Schnitten" checked={soundDesign} onChange={setSoundDesign} disabled={running} />
            <SwitchField
              label="Untertitel, wenn jemand spricht"
              help="Die Sprache wird auf diesem Computer erkannt. Bei TikTok, Reels und Shorts werden sie eingebrannt."
              checked={subtitles}
              onChange={setSubtitles}
              disabled={running}
            />
            <SwitchField label="Fertiges Video erstellen und hochladen" help="Damit das Team es gleich ansehen kann." checked={renderVideo} onChange={setRenderVideo} disabled={running} />
            <SwitchField label="Direkt zur Freigabe einreichen" checked={submit} onChange={setSubmit} disabled={running} />
          </CardBody>
        </Card>

        {rows && (
          <Card ref={progressRef}>
            <CardHeader title="Fortschritt" actions={running && <Button size="sm" variant="ghost" onClick={cancel}><Square />Abbrechen</Button>} />
            <CardBody className="flex flex-col gap-2">
              <Progress value={overall * 100} label="Gesamtfortschritt" />
              <ol className="flex flex-col gap-1">
                {rows.map((r) => (
                  <li key={r.id} className={cn('flex items-center gap-2 text-ui', r.state === 'pending' && 'text-muted')}>
                    <StepIcon state={r.state} />
                    <span>{r.label}</span>
                    {r.note && <span className="truncate text-micro text-muted">· {r.note}</span>}
                    {r.state === 'running' && r.fraction !== undefined && <span className="ml-auto font-mono text-micro">{Math.round(r.fraction * 100)} %</span>}
                  </li>
                ))}
              </ol>
              {error && <Notice tone={error === 'Abgebrochen.' ? 'info' : 'danger'}>{error}</Notice>}
            </CardBody>
          </Card>
        )}

        <div className="flex justify-end gap-2">
          <Button onClick={() => void navigate({ name: 'library' })} disabled={running}>
            Zurück
          </Button>
          <Button variant="primary" size="lg" disabled={running || clips.length === 0} onClick={() => void start()}>
            {running ? <Spinner /> : <Clapperboard />}
            Video erstellen
          </Button>
        </div>
      </div>
      <AssetPicker
        open={picking}
        onOpenChange={setPicking}
        kind="video"
        title="Clip aus der Bibliothek"
        trust="trusted"
        onPick={(f) => setClips((c) => (c.some((x) => JSON.stringify(x.source) === JSON.stringify(f.source)) ? c : [...c, f]))}
      />
    </Main>
  );
}

function StepIcon({ state }: { state: StepState }) {
  switch (state) {
    case 'running':
      return <Spinner className="size-3.5" />;
    case 'done':
      return <Check className="size-3.5 text-success" aria-label="fertig" />;
    case 'skipped':
      return <Minus className="size-3.5 text-muted" aria-label="übersprungen" />;
    case 'failed':
      return <X className="size-3.5 text-danger" aria-label="fehlgeschlagen" />;
    default:
      return <CircleDashed className="size-3.5" aria-hidden="true" />;
  }
}
