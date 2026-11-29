import { formatBytes } from '@fanout/ui/format';
import { Button } from '@fanout/ui/components/button';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Input } from '@fanout/ui/components/input';
import { Progress } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { Captions, Download, X } from 'lucide-react';
import { useRef, useState } from 'react';
import { LANGUAGES } from '../../../../../lib/constants';
import { isCanceled, STAGE_LABEL, transcribe, type Job, type WhisperModelStatus } from '../../../../../lib/engine';
import { HubError } from '../../../../../lib/hub';
import { queryClient } from '../../../../../lib/query';
import { engineKeys, useEngineSettings } from '../../../../MediaSettings';
import { Hint, PanelSection } from '../common';
import { buildCues } from './cues';
import { defaultStyleFor } from './presets';
import { BUILTIN_PRESETS, fullStyle, scaledPreset } from './style';
import { transcribeProject, type TranscribeProgress, type TranscribeRun } from './transcripts';
import { useSubtitles, withSubtitles } from './useSubtitles';

type Busy = { kind: 'download'; fraction: number } | { kind: 'transcribe'; progress: TranscribeProgress | null } | null;

export function TranscribeSection() {
  const { ed, cues, subs } = useSubtitles();
  const { project, readOnly, trust, resolve, post } = ed;
  const settings = useEngineSettings();
  const models = useQuery({ queryKey: engineKeys.models, queryFn: transcribe.models });
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const [model, setModel] = useState<string | null>(null);
  const [language, setLanguage] = useState<string | null>(null);
  const [prompt, setPrompt] = useState('');
  const [busy, setBusy] = useState<Busy>(null);
  const cancel = useRef<(() => void) | null>(null);

  const modelId = model ?? settings.data?.whisper_model ?? 'small';
  const lang = language ?? subs?.language ?? settings.data?.whisper_language ?? 'de';
  const list = models.data ?? [];
  const chosen: WhisperModelStatus | undefined = list.find((m) => m.id === modelId);
  const missing = !!chosen && !chosen.downloaded;
  const hasVideo = (project.video ?? []).length > 0;

  const download = async () => {
    if (!chosen) return;
    setBusy({ kind: 'download', fraction: 0 });
    const job: Job<WhisperModelStatus[]> = transcribe.downloadModel(chosen.id, (p) => setBusy({ kind: 'download', fraction: p.fraction }));
    cancel.current = job.cancel;
    try {
      queryClient.setQueryData(engineKeys.models, await job.promise);
      toast({ tone: 'success', title: 'Sprachmodell geladen' });
    } catch (err) {
      if (!isCanceled(err)) fail('Download fehlgeschlagen', err);
    } finally {
      cancel.current = null;
      setBusy(null);
    }
  };

  const run = async () => {
    if (cues.length) {
      const ok = await confirm({
        title: 'Untertitel neu erstellen?',
        description: 'Die bisherigen Untertitel und deine Änderungen daran werden ersetzt. Mit „Rückgängig“ kommst du zurück.',
        confirmLabel: 'Neu erstellen',
      });
      if (!ok) return;
    }
    setBusy({ kind: 'transcribe', progress: null });
    const job: TranscribeRun = transcribeProject(project, { model: modelId, language: lang, prompt, trust, resolve }, (progress) => setBusy({ kind: 'transcribe', progress }));
    cancel.current = job.cancel;
    try {
      const { words, language: detected } = await job.promise;
      if (!words.length) {
        toast({ tone: 'info', title: 'Keine Sprache erkannt', description: 'In diesem Video wurde nichts Gesprochenes gefunden.' });
        return;
      }
      const vertical = project.canvas.height > project.canvas.width;
      const fallback = scaledPreset(BUILTIN_PRESETS.find((p) => p.id === (vertical ? 'builtin:bold-yellow' : 'builtin:minimal'))!, project.canvas);
      const style =
        subs?.style ??
        defaultStyleFor(
          settings.data,
          post.targets.map((t) => t.channel.id),
        ) ??
        fallback;
      const f = fullStyle(style);
      const next = buildCues(words, { maxChars: f.max_chars_per_line, maxLines: f.max_lines });
      ed.update((p) =>
        withSubtitles(p, (s) => ({
          ...s,
          cues: next,
          style,
          burn_in: s.burn_in ?? true,
          language: detected && detected !== 'auto' ? detected : lang === 'auto' ? 'de' : lang,
          youtube_captions: s.youtube_captions ?? true,
        })),
      );
      toast({ tone: 'success', title: `${next.length} Untertitel erstellt`, description: 'Prüfe den Text unten – Namen und Fachbegriffe erkennt das Modell nicht immer.' });
    } catch (err) {
      if (isCanceled(err)) return;
      if (err instanceof HubError && err.code === 'model_missing') {
        void models.refetch();
        fail('Sprachmodell fehlt', new HubError(0, 'model_missing', 'Bitte das Sprachmodell zuerst laden.'));
      } else fail('Untertitel konnten nicht erstellt werden', err);
    } finally {
      cancel.current = null;
      setBusy(null);
    }
  };

  const p = busy?.kind === 'transcribe' ? busy.progress : null;
  const fraction = busy?.kind === 'download' ? busy.fraction : p ? (p.done + p.fraction) / Math.max(1, p.total) : 0;
  const label =
    busy?.kind === 'download'
      ? 'Sprachmodell wird geladen'
      : p
        ? `${STAGE_LABEL[p.stage] ?? 'Sprache wird erkannt'}${p.total > 1 ? ` (Datei ${Math.min(p.done + 1, p.total)} von ${p.total})` : ''}`
        : 'Wird vorbereitet';

  return (
    <PanelSection title="Automatische Untertitel">
      <Hint>Die Spracherkennung läuft auf diesem Computer. Schnitte im Video werden berücksichtigt.</Hint>
      <div className="grid grid-cols-2 gap-1.5">
        <Select
          aria-label="Sprachmodell"
          value={modelId}
          onChange={setModel}
          disabled={!!busy || readOnly}
          options={list.map((m) => ({ value: m.id, label: `${m.label}${m.downloaded ? '' : ' (nicht geladen)'}` }))}
          placeholder="Sprachmodell"
        />
        <Select
          aria-label="Gesprochene Sprache"
          value={lang}
          onChange={setLanguage}
          disabled={!!busy || readOnly}
          options={[{ value: 'auto', label: 'Sprache erkennen' }, ...LANGUAGES.map((l) => ({ value: l.code, label: l.label }))]}
        />
      </div>
      <Input
        placeholder="Namen und Begriffe (optional)"
        title="Hilft dem Modell, Namen, Marken und Fachwörter richtig zu schreiben"
        value={prompt}
        onChange={(e) => setPrompt(e.target.value)}
        disabled={!!busy || readOnly}
        aria-label="Namen und Begriffe"
      />
      {chosen && missing && !busy && (
        <Notice tone="info">
          „{chosen.label}“ ({formatBytes(chosen.size_bytes)}) ist noch nicht auf diesem Computer.{' '}
          <Button size="sm" variant="link" onClick={() => void download()} disabled={readOnly}>
            <Download />
            Jetzt laden
          </Button>
        </Notice>
      )}
      {busy ? (
        <div className="flex flex-col gap-1">
          <div className="flex items-center justify-between text-xs">
            <span className="text-muted">{label}</span>
            <span className="font-mono">{Math.round(fraction * 100)} %</span>
          </div>
          <div className="flex items-center gap-2">
            <Progress value={fraction * 100} className="flex-1" label={label} />
            <Button size="icon-sm" variant="ghost" aria-label="Abbrechen" title="Abbrechen" onClick={() => cancel.current?.()}>
              <X />
            </Button>
          </div>
        </div>
      ) : (
        <Button size="sm" variant={cues.length ? 'default' : 'primary'} className="self-start" onClick={() => void run()} disabled={readOnly || !hasVideo || missing || !chosen}>
          <Captions />
          {cues.length ? 'Neu erstellen' : 'Untertitel erstellen'}
        </Button>
      )}
    </PanelSection>
  );
}
