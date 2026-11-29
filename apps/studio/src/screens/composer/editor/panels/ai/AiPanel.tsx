/**
 * Editor panel "KI": marks the strongest moments of the video on the timeline (local AI highlights) and opens
 * long → shorts. Imported from editor/extensions.ts; registers itself at the bottom of this module.
 */
import { Button } from '@fanout/ui/components/button';
import { Notice } from '@fanout/ui/components/notice';
import { Progress } from '@fanout/ui/components/misc';
import { Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { plural } from '@fanout/ui/format';
import { Scissors, Sparkles } from 'lucide-react';
import { createElement, useState } from 'react';
import { errorMessage } from '../../../../../lib/hub';
import type { Project } from '../../../../../lib/project';
import { clipSpans } from '../../ops';
import { registerEditorPanel } from '../../panels';
import { useEditor } from '../../EditorContext';
import { Hint, PanelSection } from '../common';
import { isAiUnavailable, LocalAiHint, useLocalAiStatus } from '../../../ai/localAiStatus';
import { findHighlights, highlightSegments } from '../../../ai/shorts';
import { LONG_VIDEO_MS, ShortsFinder } from '../../../ai/ShortsFinder';
import { segmentsFromTranscript, useTranscript } from '../../../ai/transcript';
import { TranscriptStatus } from '../../../ai/TranscriptStatus';

/** Timeline range of a source range of `mediaId` (first clip that contains its start), or null. */
export function sourceToTimeline(p: Project, mediaId: string, start: number, end: number): { at_ms: number; duration_ms: number } | null {
  for (const span of clipSpans(p)) {
    const c = span.clip;
    if (c.source.kind !== 'media' || c.source.id !== mediaId) continue;
    if (start < c.in_ms || start >= c.out_ms) continue;
    const speed = c.speed ?? 1;
    const at = span.start + (start - c.in_ms) / speed;
    const until = span.start + (Math.min(end, c.out_ms) - c.in_ms) / speed;
    return { at_ms: Math.round(at), duration_ms: Math.max(1, Math.round(until - at)) };
  }
  return null;
}

export function AiPanel() {
  const { project, media, post, markers, analysisFor, readOnly } = useEditor();
  const ai = useLocalAiStatus();
  const { toast } = useToast();
  const transcript = useTranscript(media?.id ?? null, null);
  const [busy, setBusy] = useState<number | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [shorts, setShorts] = useState(false);

  if (!media) return <PanelSection title="KI">{<Hint>Für die KI-Werkzeuge braucht der Post ein Video.</Hint>}</PanelSection>;

  const mark = async () => {
    setError(null);
    setBusy(0);
    try {
      const t = transcript.transcript ?? (await transcript.run());
      if (!t) return;
      const a = analysisFor({ kind: 'media', id: media.id });
      const segs = highlightSegments(segmentsFromTranscript(t), a?.energy ?? null, a?.scenes ?? []);
      const found = await findHighlights(segs, { count: 8, min_ms: 15_000, max_ms: 60_000 }, (d, n) => setBusy(n ? d / n : 0));
      const input = found
        .map((h) => {
          const r = sourceToTimeline(project, media.id, h.start_ms, h.end_ms);
          return r ? { ...r, kind: 'highlight' as const, label: h.hook, score: h.score } : null;
        })
        .filter((m): m is NonNullable<typeof m> => !!m);
      markers.add(input, { origin: 'ai', replace: true });
      toast({
        tone: 'success',
        title: input.length ? `${plural(input.length, 'Highlight', 'Highlights')} markiert` : 'Keine Highlights im Schnitt gefunden',
        description: input.length ? 'Sie stehen als Vorschläge in der Zeitleiste und unter „Marker“.' : undefined,
      });
    } catch (err) {
      setError(err);
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <PanelSection title="Highlights">
        {ai.state === 'missing' && <LocalAiHint compact message={ai.message} detail={ai.detail} onRetry={ai.recheck} />}
        <TranscriptStatus t={transcript} hasVideo optional={false} />
        <Button onClick={() => void mark()} disabled={readOnly || busy !== null || ai.state !== 'ready' || transcript.running}>
          {busy !== null ? <Spinner /> : <Sparkles aria-hidden="true" />}
          Stärkste Stellen markieren
        </Button>
        {busy !== null && busy > 0 && <Progress value={busy * 100} label="Fortschritt der Highlight-Suche" />}
        {!!error && (isAiUnavailable(error) ? <LocalAiHint compact message={errorMessage(error)} /> : <Notice tone="danger">{errorMessage(error)}</Notice>)}
        <Hint>Die lokale KI bewertet Gesprochenes, Lautstärke und Schnitte und setzt Highlight-Marker (15–60 s) mit Aufhänger.</Hint>
      </PanelSection>
      {(media.duration_ms ?? 0) >= LONG_VIDEO_MS && (
        <PanelSection title="Shorts">
          <Button onClick={() => setShorts(true)}>
            <Scissors aria-hidden="true" />
            Shorts aus diesem Video
          </Button>
          <Hint>Legt die besten Stellen als neue Entwürfe im Hochformat an – dieser Schnitt bleibt unverändert.</Hint>
        </PanelSection>
      )}
      {shorts && <ShortsFinder post={post} media={media} channelIds={post.targets.map((t) => t.channel.id)} onClose={() => setShorts(false)} />}
    </>
  );
}

registerEditorPanel({ id: 'ai', label: 'KI', icon: createElement(Sparkles, { className: 'size-3.5', 'aria-hidden': true }), order: 70, component: AiPanel });
