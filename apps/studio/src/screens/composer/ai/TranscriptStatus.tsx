/** "Grundlage" row of the AI tools: where the spoken text comes from, and a button to transcribe locally. */
import { Button } from '@fanout/ui/components/button';
import { Progress } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { plural } from '@fanout/ui/format';
import { AudioLines, X } from 'lucide-react';
import { HubError, errorMessage } from '../../../lib/hub';
import { transcriptionHint, type TranscriptState } from './transcript';

export function TranscriptStatus({ t, hasVideo, optional = true }: { t: TranscriptState; hasVideo: boolean; optional?: boolean }) {
  const hint = t.error instanceof HubError ? transcriptionHint(t.error.code) : null;
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <AudioLines className="size-3.5 text-muted" aria-hidden="true" />
        {t.segments ? (
          <span>
            {t.source?.kind === 'subtitles' ? 'Untertitel des Projekts' : 'Gesprochener Text (auf diesem Computer erkannt)'} ·{' '}
            {plural(t.segments.length, 'Abschnitt', 'Abschnitte')}
          </span>
        ) : t.running ? (
          <span>Sprache wird erkannt…</span>
        ) : (
          <span className="text-muted">
            {hasVideo ? 'Noch kein gesprochener Text.' : 'Kein Video.'}
            {optional && ' Vorschläge entstehen dann nur aus Titel und Text.'}
          </span>
        )}
        {hasVideo && !t.segments && !t.running && (
          <Button size="sm" className="ml-auto" onClick={() => void t.run()}>
            Video jetzt anhören
          </Button>
        )}
        {t.running && (
          <Button size="sm" variant="ghost" className="ml-auto" onClick={t.cancel}>
            <X aria-hidden="true" />
            Abbrechen
          </Button>
        )}
      </div>
      {t.running && <Progress value={Math.round(t.progress * 100)} label="Fortschritt der Spracherkennung" />}
      {!!t.error && (
        <Notice tone="warning" className="text-xs">
          <span title={t.error instanceof HubError ? t.error.detail : undefined}>{hint ?? errorMessage(t.error)}</span>
        </Notice>
      )}
    </div>
  );
}
