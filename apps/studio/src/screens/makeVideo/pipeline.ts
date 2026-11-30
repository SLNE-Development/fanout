/**
 * "Mach mir ein Video" – the reusable pipeline behind "Aus Clips erstellen". Steps (documented for the
 * CLI/MCP mirror in docs/roadmap/make-video.md):
 *
 *   analyse   probe + analyse every clip (energy, scenes, onsets → interesting moments)
 *   select    sharpness at the moments, pick the best non-duplicate segments to fill the target length
 *   music     synth preset fitted to the length (rendered locally, optionally saved to the asset library)
 *   cut       beat-synced cut of the segments onto the music grid (energy-matched)
 *   extras    steps registered by feature packages (auto-reframe, subtitles – see ./extras.ts)
 *   sound     optional sound design (whoosh/impact stem at the cuts)
 *   project   the finished Project (clips, music with ducking, beat markers)
 *
 * The draft post (render, upload, create, submit for review) is done by the screen with the user's session.
 * Everything here runs locally; no network except downloading library clips/assets from the Hub.
 */
import { media as engineMedia, type Analysis, type Job, type JobProgress, type Trust } from '../../lib/engine';
import { newProject, type Clip, type MediaSource, type Project } from '../../lib/project';
import { synth, type MusicRender, type SongView } from '../../lib/synth';
import { addMarkers } from '../composer/editor/markers';
import { newId } from '../composer/editor/ops';
import { resolveSource } from '../composer/editor/resolve';
import { beatCut, beatMarkers, cutTimes, pickSegments, placeGrid, soundDesignMarkers, type ClipCandidate, type Segment } from '../composer/editor/music/beatSync';
import { hasSpeech, musicTrack } from '../composer/editor/music/shared';

export type Direction = 'tiktok' | 'reels' | 'shorts' | 'youtube';

export const DIRECTION: Record<Direction, { label: string; width: number; height: number; preset: 'tiktok' | 'reels' | 'shorts' | 'youtube'; seconds: number; platform: 'tiktok' | 'instagram' | 'youtube' }> = {
  tiktok: { label: 'TikTok', width: 1080, height: 1920, preset: 'tiktok', seconds: 30, platform: 'tiktok' },
  reels: { label: 'Instagram Reels', width: 1080, height: 1920, preset: 'reels', seconds: 30, platform: 'instagram' },
  shorts: { label: 'YouTube Shorts', width: 1080, height: 1920, preset: 'shorts', seconds: 30, platform: 'youtube' },
  youtube: { label: 'YouTube (quer)', width: 1920, height: 1080, preset: 'youtube', seconds: 60, platform: 'youtube' },
};

export type MakeVideoInput = {
  clips: { source: MediaSource; name: string }[];
  /** Synth preset id, or 'auto' (picked from the prompt). */
  style: string;
  targetSeconds: number;
  direction: Direction;
  prompt: string;
  /** Sound effects at the cuts. */
  soundDesign: boolean;
  /** Subtitles from the spoken words (when someone speaks and the speech model is on this computer). */
  subtitles?: boolean;
  trust: Trust;
};

export type StepId = 'analyse' | 'select' | 'music' | 'cut' | 'extras' | 'sound' | 'project';
export type StepState = 'pending' | 'running' | 'done' | 'skipped' | 'failed';

export const STEP_LABEL: Record<StepId, string> = {
  analyse: 'Clips ansehen',
  select: 'Beste Stellen auswählen',
  music: 'Musik erzeugen',
  cut: 'Im Takt schneiden',
  extras: 'Format und Untertitel',
  sound: 'Soundeffekte',
  project: 'Projekt zusammenstellen',
};

export type Hooks = {
  onStep: (step: StepId, state: StepState, fraction?: number, note?: string) => void;
  /** Called with every cancellable engine job, so the screen can cancel it. */
  onJob?: (job: Job<unknown>) => void;
  isCancelled: () => boolean;
};

export type MakeVideoExtraContext = {
  input: MakeVideoInput;
  trust: Trust;
  onProgress: (f: number) => void;
  /** Analysis of a clip's source (null when it could not be analysed). */
  analysisFor: (source: MediaSource) => Analysis | null;
  /** True when the clips are mostly not silent (someone speaks). */
  speech: boolean;
};

/**
 * Step from a feature package (auto-reframe, subtitles). Return the project unchanged when there is nothing to
 * do; throw `SkipExtra` (or any error) to report the step as skipped – errors never stop the pipeline.
 */
export type MakeVideoExtra = {
  id: string;
  label: string;
  run: (project: Project, ctx: MakeVideoExtraContext) => Promise<Project>;
};

/** Thrown by an extra that cannot run here (e.g. the speech model is missing); the message is shown. */
export class SkipExtra extends Error {}

const extras: MakeVideoExtra[] = [];

/** Lets a feature package (E2 subtitles, E3 reframe) join the pipeline. */
export function registerMakeVideoExtra(extra: MakeVideoExtra): () => void {
  extras.push(extra);
  return () => {
    const i = extras.indexOf(extra);
    if (i >= 0) extras.splice(i, 1);
  };
}

export class Cancelled extends Error {
  code = 'canceled';
  constructor() {
    super('Abgebrochen.');
  }
}

/** Preset from the prompt when the style is "automatisch". */
export function styleFromPrompt(prompt: string, direction: Direction): string {
  const p = prompt.toLowerCase();
  const rules: [RegExp, string][] = [
    [/(ruhig|entspann|chill|tutorial|erklär|kochen|rezept|lern)/, 'lofi_chill'],
    [/(sport|action|fitness|workout|lauf|training|auto|rennen)/, 'techno_driving'],
    [/(natur|landschaft|reise|urlaub|berg|meer|film|drohne)/, 'ambient_cinematic'],
    [/(party|club|tanz|event|feier|festival)/, 'house'],
    [/(retro|gaming|spiel|80er|neon)/, 'synthwave'],
    [/(produkt|firma|unternehmen|team|launch|angebot)/, 'pop_corporate'],
    [/(dunkel|nacht|spannung|horror)/, 'techno_dark'],
    [/(hip.?hop|rap|street|reaktion)/, 'trap'],
  ];
  for (const [re, id] of rules) if (re.test(p)) return id;
  return direction === 'youtube' ? 'pop_corporate' : 'house';
}

export type MakeVideoResult = {
  project: Project;
  music: MusicRender;
  song: SongView;
  segments: Segment[];
  /** Extras that ran, and those that are not installed. */
  extrasRun: string[];
  extrasSkipped: string[];
};

function check(h: Hooks) {
  if (h.isCancelled()) throw new Cancelled();
}

async function track<T>(h: Hooks, job: Job<T>): Promise<T> {
  h.onJob?.(job as Job<unknown>);
  return job.promise;
}

export async function runMakeVideo(input: MakeVideoInput, h: Hooks): Promise<MakeVideoResult> {
  const { trust } = input;
  if (input.clips.length === 0) throw new Error('Mindestens einen Clip auswählen.');
  const targetMs = Math.round(input.targetSeconds * 1000);

  // 1. Analyse ------------------------------------------------------------------------------------------
  h.onStep('analyse', 'running', 0);
  const paths: string[] = [];
  const analyses: (Analysis | null)[] = [];
  for (const [i, c] of input.clips.entries()) {
    check(h);
    const path = await resolveSource(c.source, trust);
    paths.push(path);
    const job = engineMedia.analyze(path, trust, (p: JobProgress) => h.onStep('analyse', 'running', (i + p.fraction) / input.clips.length, c.name));
    try {
      analyses.push(await track(h, job));
    } catch (err) {
      if (h.isCancelled()) throw new Cancelled();
      if ((err as { code?: string })?.code === 'canceled') throw new Cancelled();
      // A clip that cannot be analysed is still used (its middle part).
      const info = await engineMedia.probe(path, trust).catch(() => null);
      analyses.push(info ? { info, silences: [], loudness: null, energy: null, beats: null, scenes: [], moments: [] } : null);
    }
  }
  const usable = analyses.map((a, i) => (a && a.info.video && !a.info.is_image ? i : -1)).filter((i) => i >= 0);
  if (!usable.length) throw new Error('Keiner der Clips enthält ein Video.');
  h.onStep('analyse', 'done');

  // 2. Select -------------------------------------------------------------------------------------------
  h.onStep('select', 'running', 0);
  const candidates: ClipCandidate[] = [];
  for (const [n, i] of usable.entries()) {
    check(h);
    const a = analyses[i]!;
    const moments = a.moments.slice(0, 8);
    const sharpness = moments.length ? await synth.sharpness(paths[i]!, moments.map((m) => (m.start_ms + m.end_ms) / 2), trust).catch(() => []) : [];
    candidates.push({ clip: i, durationMs: a.info.duration_ms, moments, sharpness });
    h.onStep('select', 'running', (n + 1) / usable.length);
  }
  // A little more material than needed: the beat cut trims to the music.
  const segments = pickSegments(candidates, { targetMs: targetMs * 1.15, minMs: 1200, maxMs: targetMs > 45_000 ? 6000 : 4000, order: 'input' });
  if (!segments.length) throw new Error('In den Clips wurde nichts Brauchbares gefunden – sind sie sehr kurz?');
  const materialMs = segments.reduce((s, x) => s + (x.out_ms - x.in_ms), 0);
  h.onStep('select', 'done', 1, `${segments.length} Stellen`);

  // 3. Music --------------------------------------------------------------------------------------------
  check(h);
  h.onStep('music', 'running', 0);
  const seconds = Math.max(5, Math.min(input.targetSeconds, materialMs / 1000));
  const style = input.style === 'auto' ? styleFromPrompt(input.prompt, input.direction) : input.style;
  const song = await synth.instantiate(style, { seconds, intensity: 0.7, variation: 0 });
  const music = await track(h, synth.render(song.text, null, (p) => h.onStep('music', 'running', p.fraction)));
  h.onStep('music', 'done');

  // 4. Beat cut -----------------------------------------------------------------------------------------
  check(h);
  h.onStep('cut', 'running', 0);
  const clips: Clip[] = segments.map((s) => ({ id: newId('clip'), source: input.clips[s.clip]!.source, in_ms: s.in_ms, out_ms: s.out_ms }));
  const facts = segments.map((s) => {
    const a = analyses[s.clip]!;
    const env = a.energy;
    const from = env ? Math.floor(s.in_ms / env.hop_ms) : 0;
    const to = env ? Math.max(from + 1, Math.ceil(s.out_ms / env.hop_ms)) : 0;
    const slice = env?.normalized.slice(from, to) ?? [];
    return {
      sourceDuration: a.info.duration_ms,
      moments: a.moments.filter((m) => m.start_ms >= s.in_ms - 500 && m.end_ms <= s.out_ms + 500),
      energy: slice.length ? slice.reduce((x, y) => x + y, 0) / slice.length : s.score,
    };
  });
  const grid = placeGrid(music.grid, { start_ms: 0, in_ms: 0, out_ms: music.duration_ms });
  const cut = beatCut(clips, facts, grid, { unit: 'energy', order: 'energy', alignMoments: false, endMs: Math.round(music.duration_ms) });
  h.onStep('cut', 'done', 1, `${cut.cuts.length} Schnitte`);

  // 5. Project (canvas, clips, music, markers) ------------------------------------------------------------------------------------------
  const dir = DIRECTION[input.direction];
  let project = newProject(dir.width, dir.height, 30);
  project.video = cut.clips;
  const analysisBySource = (src: MediaSource) => {
    const i = input.clips.findIndex((c) => JSON.stringify(c.source) === JSON.stringify(src));
    return i >= 0 ? analyses[i] ?? null : null;
  };
  const speech = hasSpeech(cut.clips, analysisBySource);
  const total = cut.clips.reduce((s, c) => s + (c.out_ms - c.in_ms), 0);
  project.audio = [musicTrack({ kind: 'path', path: music.path }, total, music.duration_ms, speech)];
  project = addMarkers(project, beatMarkers(grid, total), { origin: 'music' });

  // 6. Extras (auto-reframe, subtitles) ---------------------------------------------------------------
  const extrasRun: string[] = [];
  const extrasSkipped: string[] = [];
  if (!extras.length) h.onStep('extras', 'skipped', 1, 'Nicht verfügbar');
  else {
    h.onStep('extras', 'running', 0);
    for (const [i, x] of extras.entries()) {
      check(h);
      try {
        project = await x.run(project, {
          input,
          trust,
          analysisFor: analysisBySource,
          speech,
          onProgress: (f) => h.onStep('extras', 'running', (i + f) / extras.length, x.label),
        });
        extrasRun.push(x.label);
      } catch (err) {
        if (h.isCancelled()) throw new Cancelled();
        extrasSkipped.push(err instanceof SkipExtra && err.message ? `${x.label} (${err.message})` : x.label);
      }
    }
    h.onStep('extras', 'done', 1, extrasSkipped.length ? `Übersprungen: ${extrasSkipped.join(', ')}` : undefined);
  }

  // 7. Sound design (editor/music: whoosh at the cuts, impact at text overlays) ---------------------------
  if (!input.soundDesign) h.onStep('sound', 'skipped', 1, 'Nicht gewählt');
  else {
    check(h);
    h.onStep('sound', 'running', 0);
    const markers = soundDesignMarkers(cutTimes(project.video ?? []), project.overlays ?? [], total, { cut: 'whoosh', text: 'impact', riserToDrop: false, intensity: 0.45 });
    const sfx = markers.length ? await synth.sfx(markers, total, 7).catch(() => null) : null;
    if (sfx) {
      project.audio = [...(project.audio ?? []), musicTrack({ kind: 'path', path: sfx.path }, total, total, false, 'sfx')];
      h.onStep('sound', 'done', 1, `${markers.length} Effekte`);
    } else h.onStep('sound', 'skipped', 1, markers.length ? 'Konnten nicht erzeugt werden' : 'Keine Schnitte');
  }

  h.onStep('project', 'running', 0);
  h.onStep('project', 'done');
  return { project, music, song, segments, extrasRun, extrasSkipped };
}
