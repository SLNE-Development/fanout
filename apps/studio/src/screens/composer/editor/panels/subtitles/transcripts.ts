/**
 * Transcribing the project's speech: every source of the main video track is transcribed once (cached per
 * file, model and language) and the words are mapped onto the edited timeline (see timeMap.ts).
 */
import { HubError } from '../../../../../lib/hub';
import { transcribe, type JobProgress, type Transcript, type Trust } from '../../../../../lib/engine';
import type { MediaSource, Project } from '../../../../../lib/project';
import { sourceKey } from '../../ops';
import { mapTranscriptsToTimeline, spokenSources, type SourceSegment, type TimelineWord } from './timeMap';

const STORE_KEY = 'fanout.transcripts';
const MAX_STORED = 12;
const memory = new Map<string, Transcript>();

type Stored = Record<string, { t: Transcript; at: number }>;

function readStore(): Stored {
  try {
    return JSON.parse(localStorage.getItem(STORE_KEY) ?? '{}') as Stored;
  } catch {
    return {};
  }
}

function cacheKey(source: MediaSource, model: string, language: string): string {
  return `${sourceKey(source)}|${model}|${language}`;
}

export function cachedTranscript(source: MediaSource, model: string, language: string): Transcript | null {
  const key = cacheKey(source, model, language);
  const hit = memory.get(key) ?? readStore()[key]?.t ?? null;
  if (hit) memory.set(key, hit);
  return hit;
}

function remember(source: MediaSource, model: string, language: string, t: Transcript) {
  const key = cacheKey(source, model, language);
  memory.set(key, t);
  const store = readStore();
  store[key] = { t, at: Date.now() };
  const entries = Object.entries(store)
    .sort((a, b) => b[1].at - a[1].at)
    .slice(0, MAX_STORED);
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(Object.fromEntries(entries)));
  } catch {
    // Storage full: the in-memory copy still works for this session.
  }
}

export type TranscribeProgress = { done: number; total: number; stage: JobProgress['stage']; fraction: number };

export type TranscribeRun = { promise: Promise<{ words: TimelineWord[]; language: string }>; cancel: () => void };

/**
 * Transcribes all spoken sources of the project (cached ones are reused) and returns the words on the timeline.
 * `language` `auto` lets whisper detect it; the detected language is returned.
 */
export function transcribeProject(
  project: Project,
  opts: { model: string; language: string; prompt?: string; trust: Trust; resolve: (s: MediaSource) => Promise<string> },
  onProgress: (p: TranscribeProgress) => void,
): TranscribeRun {
  let canceled = false;
  let cancelJob: (() => void) | null = null;
  const run = async () => {
    const sources = spokenSources(project);
    const transcripts: Record<string, SourceSegment[]> = {};
    let language = opts.language;
    for (const [i, source] of sources.entries()) {
      if (canceled) throw new HubError(0, 'canceled', 'Abgebrochen.');
      let t = cachedTranscript(source, opts.model, opts.language);
      if (!t) {
        const path = await opts.resolve(source);
        onProgress({ done: i, total: sources.length, stage: 'decode', fraction: 0 });
        const job = transcribe.file(path, opts.trust, { model: opts.model, language: opts.language, initial_prompt: opts.prompt || undefined }, (p) =>
          onProgress({ done: i, total: sources.length, stage: p.stage, fraction: p.fraction }),
        );
        cancelJob = job.cancel;
        t = await job.promise;
        cancelJob = null;
        remember(source, opts.model, opts.language, t);
      }
      if (t.language) language = t.language;
      transcripts[sourceKey(source)] = t.segments;
    }
    onProgress({ done: sources.length, total: sources.length, stage: 'transcribe', fraction: 1 });
    return { words: mapTranscriptsToTimeline(project, transcripts), language };
  };
  return {
    promise: run(),
    cancel: () => {
      canceled = true;
      cancelJob?.();
    },
  };
}
