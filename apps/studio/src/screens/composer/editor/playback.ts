/**
 * Live preview playback: plays the source files directly in the webview and maps the timeline onto them (clip
 * in/out, speed, volume), plus music tracks with fades and a simple ducking. Best effort and low latency –
 * the exact result comes from "Vorschau rendern".
 */
import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { timelineMs, type AudioTrack, type MediaSource, type Project } from '../../../lib/project';
import type { Clock } from './EditorContext';
import { clipSpans, sourceKey, sourceTime, spanAt, type ClipSpan } from './ops';

const dbToGain = (db: number) => Math.pow(10, db / 20);
/** Music volume while someone speaks (ducking preview). */
const DUCK_GAIN = 0.35;

export type Playback = {
  videoRef: RefObject<HTMLVideoElement | null>;
  audioRefs: RefObject<Map<string, HTMLAudioElement>>;
  playing: boolean;
  /** Current shuttle rate (negative = backwards). */
  rate: number;
  play: () => void;
  pause: () => void;
  toggle: () => void;
  seek: (ms: number) => void;
  /** J/K/L: -1 = backwards (faster on repeat), 0 = stop, 1 = forwards (faster on repeat). */
  shuttle: (direction: -1 | 0 | 1) => void;
};

function trackGain(track: AudioTrack, local: number, ducked: boolean): number {
  const len = track.out_ms - (track.in_ms ?? 0);
  let g = dbToGain(track.gain_db ?? 0);
  const fi = track.fade_in_ms ?? 0;
  const fo = track.fade_out_ms ?? 0;
  if (fi > 0 && local < fi) g *= local / fi;
  if (fo > 0 && local > len - fo) g *= Math.max(0, (len - local) / fo);
  if (track.duck && ducked) g *= DUCK_GAIN;
  return Math.max(0, Math.min(1, g));
}

export function usePlayback(project: Project, urls: Record<string, string | undefined>, clock: Clock): Playback {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const audioRefs = useRef(new Map<string, HTMLAudioElement>());
  const [playing, setPlaying] = useState(false);
  const [rate, setRate] = useState(0);
  const state = useRef({ span: null as ClipSpan | null, loading: false, raf: 0, last: 0, rate: 0 });
  const projectRef = useRef(project);
  projectRef.current = project;
  const urlsRef = useRef(urls);
  urlsRef.current = urls;
  const spans = useMemo(() => clipSpans(project), [project]);
  const spansRef = useRef(spans);
  spansRef.current = spans;

  const urlOf = (s: MediaSource) => urlsRef.current[sourceKey(s)];

  /** Puts the video element on the frame for timeline time `t`. Resolves when it is there. */
  const show = useCallback((t: number, autoplay: boolean): Promise<void> => {
    const v = videoRef.current;
    const span = spanAt(projectRef.current, t);
    if (!v || !span) return Promise.resolve();
    const url = urlOf(span.clip.source);
    state.current.span = span;
    if (!url) return Promise.resolve();
    const target = Math.max(0, sourceTime(span.clip, t - span.start) / 1000);
    const speed = span.clip.speed ?? 1;
    const apply = () => {
      if (Math.abs(v.currentTime - target) > 0.03) v.currentTime = target;
      v.playbackRate = Math.min(16, Math.max(0.0625, speed * Math.max(1, Math.abs(state.current.rate))));
      v.volume = Math.max(0, Math.min(1, span.clip.volume ?? 1));
      if (autoplay) void v.play().catch(() => undefined);
    };
    if (v.dataset.src !== url) {
      state.current.loading = true;
      v.dataset.src = url;
      v.src = url;
      return new Promise((resolve) => {
        const done = () => {
          v.removeEventListener('loadeddata', done);
          v.removeEventListener('error', done);
          state.current.loading = false;
          apply();
          resolve();
        };
        v.addEventListener('loadeddata', done);
        v.addEventListener('error', done);
      });
    }
    apply();
    return Promise.resolve();
  }, []);

  const syncAudio = useCallback((t: number, run: boolean) => {
    const p = projectRef.current;
    const span = spanAt(p, t);
    const ducked = !!span && (span.clip.volume ?? 1) > 0;
    for (const track of p.audio ?? []) {
      const el = track.id ? audioRefs.current.get(track.id) : undefined;
      if (!el) continue;
      const local = t - track.start_ms;
      const len = track.out_ms - (track.in_ms ?? 0);
      if (local < 0 || local >= len || !run) {
        if (!el.paused) el.pause();
        if (!run && local >= 0 && local < len) el.currentTime = ((track.in_ms ?? 0) + local) / 1000;
        continue;
      }
      const desired = ((track.in_ms ?? 0) + local) / 1000;
      if (Math.abs(el.currentTime - desired) > 0.25) el.currentTime = desired;
      el.volume = trackGain(track, local, ducked);
      if (el.paused) void el.play().catch(() => undefined);
    }
  }, []);

  const stopLoop = () => {
    cancelAnimationFrame(state.current.raf);
    state.current.raf = 0;
  };

  const pause = useCallback(() => {
    stopLoop();
    state.current.rate = 0;
    setRate(0);
    videoRef.current?.pause();
    syncAudio(clock.get(), false);
    setPlaying(false);
  }, [clock, syncAudio]);

  const forwardTick = useCallback(() => {
    const v = videoRef.current;
    const span = state.current.span;
    if (!v || !span) return pause();
    if (!state.current.loading) {
      const srcMs = v.currentTime * 1000;
      const speed = span.clip.speed ?? 1;
      if (srcMs >= span.clip.out_ms - 15 || v.ended) {
        const next = spansRef.current[span.index + 1];
        if (!next) {
          clock.set(span.end);
          return pause();
        }
        clock.set(next.start);
        void show(next.start, true);
      } else {
        const t = Math.min(span.end, span.start + Math.max(0, srcMs - span.clip.in_ms) / speed);
        clock.set(t);
      }
      syncAudio(clock.get(), true);
    }
    state.current.raf = requestAnimationFrame(forwardTick);
  }, [clock, pause, show, syncAudio]);

  const reverseTick = useCallback(
    (now: number) => {
      const dt = state.current.last ? now - state.current.last : 16;
      state.current.last = now;
      const t = clock.get() + dt * state.current.rate;
      if (t <= 0) {
        clock.set(0);
        void show(0, false);
        return pause();
      }
      clock.set(t);
      if (!state.current.loading) void show(t, false);
      state.current.raf = requestAnimationFrame(reverseTick);
    },
    [clock, pause, show],
  );

  const play = useCallback(() => {
    const total = timelineMs(projectRef.current);
    if (total <= 0) return;
    stopLoop();
    if (clock.get() >= total - 30) clock.set(0);
    if (state.current.rate <= 0) state.current.rate = 1;
    setRate(state.current.rate);
    setPlaying(true);
    void show(clock.get(), true).then(() => {
      if (!state.current.raf) state.current.raf = requestAnimationFrame(forwardTick);
    });
  }, [clock, forwardTick, show]);

  const toggle = useCallback(() => (playing ? pause() : play()), [playing, pause, play]);

  const seek = useCallback(
    (ms: number) => {
      const total = timelineMs(projectRef.current);
      const t = Math.max(0, Math.min(total, ms));
      clock.set(t);
      void show(t, playing && state.current.rate > 0);
      syncAudio(t, playing && state.current.rate > 0);
    },
    [clock, show, syncAudio, playing],
  );

  const shuttle = useCallback(
    (direction: -1 | 0 | 1) => {
      if (direction === 0) return pause();
      const current = state.current.rate;
      const next = Math.sign(current) === direction ? Math.min(8, Math.abs(current) * 2) * direction : direction;
      state.current.rate = next;
      setRate(next);
      stopLoop();
      if (next > 0) {
        setPlaying(true);
        void show(clock.get(), true).then(() => {
          if (!state.current.raf) state.current.raf = requestAnimationFrame(forwardTick);
        });
      } else {
        videoRef.current?.pause();
        syncAudio(clock.get(), false);
        setPlaying(true);
        state.current.last = 0;
        state.current.raf = requestAnimationFrame(reverseTick);
      }
    },
    [clock, forwardTick, pause, reverseTick, show, syncAudio],
  );

  // Edits while paused: show the frame under the playhead (also once the sources are resolved).
  const firstUrl = Object.values(urls).find(Boolean);
  useEffect(() => {
    if (!playing) void show(Math.min(clock.get(), timelineMs(project)), false);
  }, [project, firstUrl, playing, show, clock]);

  useEffect(() => () => cancelAnimationFrame(state.current.raf), []);

  return { videoRef, audioRefs, playing, rate, play, pause, toggle, seek, shuttle };
}
