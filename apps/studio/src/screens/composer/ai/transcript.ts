/**
 * Spoken text for the AI tools: the project's subtitles when there are some, otherwise a quick local
 * transcription (whisper.cpp) of the post's video. Transcripts are kept in memory per video for the session,
 * so the caption generator, hashtags and long → shorts share one run.
 */
import { useCallback, useState, useSyncExternalStore } from 'react';
import { isCanceled, transcribe, type Job, type JobProgress, type TimedText, type Transcript } from '../../../lib/engine';
import type { Project } from '../../../lib/project';
import { resolveSource } from '../editor/resolve';

export type TranscriptSource = { kind: 'subtitles' } | { kind: 'transcribed'; mediaId: string };

const cache = new Map<string, Transcript>();
const listeners = new Set<() => void>();
let version = 0;
const notify = () => {
  version++;
  listeners.forEach((l) => l());
};

/** Segments of the project's subtitle cues (timeline times), or null when it has none. */
export function segmentsFromProject(project: Project | null | undefined): TimedText[] | null {
  const cues = project?.subtitles?.cues;
  if (!cues?.length) return null;
  return cues.filter((c) => c.text.trim()).map((c) => ({ start_ms: c.start_ms, end_ms: c.end_ms, text: c.text.trim() }));
}

export function segmentsFromTranscript(t: Transcript): TimedText[] {
  return t.segments.filter((s) => s.text.trim()).map((s) => ({ start_ms: s.start_ms, end_ms: s.end_ms, text: s.text.trim() }));
}

/** Plain text of segments for the prompts (capped by the AI crate itself at 12 000 characters). */
export function plainText(segments: TimedText[]): string {
  return segments
    .map((s) => s.text)
    .join(' ')
    .replace(/\s+/g, ' ')
    .trim();
}

export function cachedTranscript(mediaId: string): Transcript | null {
  return cache.get(mediaId) ?? null;
}

export function rememberTranscript(mediaId: string, t: Transcript) {
  cache.set(mediaId, t);
  notify();
}

/** Hint for a failed transcription in plain German (model missing, ffmpeg missing …). */
export function transcriptionHint(code: string): string | null {
  switch (code) {
    case 'model_missing':
      return 'Das Sprachmodell für die Spracherkennung ist noch nicht geladen. In den Einstellungen unter „Medien & lokale KI“ herunterladen.';
    case 'ffmpeg_not_found':
      return 'Das Video-Werkzeug fehlt noch. In den Einstellungen unter „Medien & lokale KI“ einrichten.';
    case 'no_audio_stream':
      return 'Das Video hat keine Tonspur – es gibt nichts zu erkennen.';
    default:
      return null;
  }
}

export type TranscriptState = {
  /** Segments to work with, or null while none are available. */
  segments: TimedText[] | null;
  /** Full transcript with words (only after a transcription in this session). */
  transcript: Transcript | null;
  source: TranscriptSource | null;
  running: boolean;
  progress: number;
  error: unknown;
  /** Starts a local transcription of the post's video. */
  run: () => Promise<Transcript | null>;
  cancel: () => void;
};

/**
 * Transcript for a post's video. Prefers the project's subtitles; `run` transcribes `mediaId` locally
 * (`transcript` then holds the raw result with source times, e.g. for long → shorts).
 */
export function useTranscript(mediaId: string | null, project: Project | null | undefined): TranscriptState {
  useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => version,
  );
  const [job, setJob] = useState<Job<Transcript> | null>(null);
  const [progress, setProgress] = useState(0);
  const [error, setError] = useState<unknown>(null);

  const fromProject = segmentsFromProject(project);
  const cached = mediaId ? cachedTranscript(mediaId) : null;

  const run = useCallback(async () => {
    if (!mediaId) return null;
    setError(null);
    setProgress(0);
    try {
      const path = await resolveSource({ kind: 'media', id: mediaId }, 'trusted');
      const next = transcribe.file(path, 'trusted', {}, (p: JobProgress) => setProgress(p.fraction));
      setJob(next);
      const t = await next.promise;
      rememberTranscript(mediaId, t);
      return t;
    } catch (err) {
      if (!isCanceled(err)) setError(err);
      return null;
    } finally {
      setJob(null);
    }
  }, [mediaId]);

  // Subtitles are on the edited timeline (what gets published); a fresh transcription is of the raw video.
  const segments = fromProject ?? (cached ? segmentsFromTranscript(cached) : null);
  return {
    segments: segments && segments.length > 0 ? segments : null,
    transcript: cached,
    source: fromProject ? { kind: 'subtitles' } : cached && mediaId ? { kind: 'transcribed', mediaId } : null,
    running: !!job,
    progress,
    error,
    run,
    cancel: () => job?.cancel(),
  };
}
