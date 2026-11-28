/**
 * Settings → "Medien & lokale KI": the video tool (ffmpeg), speech recognition models, the local AI server and
 * the media folders projects from the Hub may read. Everything here stays on this computer.
 */
import { formatBytes } from '@fanout/ui/format';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader, CardRow } from '@fanout/ui/components/card';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Field, Input } from '@fanout/ui/components/input';
import { Progress } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { open } from '@tauri-apps/plugin-dialog';
import { openUrl } from '@tauri-apps/plugin-opener';
import { CircleCheck, Download, ExternalLink, FolderPlus, PlugZap, RefreshCw, Trash2, X } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { KeyValue, SwitchField } from '../components/ui';
import { LANGUAGES } from '../lib/constants';
import {
  DEFAULT_LOCAL_AI_URL,
  isCanceled,
  localAi,
  media,
  settings as engineSettings,
  transcribe,
  type Health,
  type Job,
  type MediaSettings,
} from '../lib/engine';
import { errorMessage, HubError } from '../lib/hub';
import { queryClient } from '../lib/query';

export const engineKeys = {
  settings: ['engine', 'settings'] as const,
  ffmpeg: ['engine', 'ffmpeg'] as const,
  models: ['engine', 'whisper-models'] as const,
};

/** Shared hook: the engine settings plus a save function that keeps the query cache in sync. */
export function useEngineSettings() {
  const query = useQuery({ queryKey: engineKeys.settings, queryFn: engineSettings.get, staleTime: Infinity });
  const save = async (patch: Partial<MediaSettings>) => {
    const current = query.data ?? (await engineSettings.get());
    const saved = await engineSettings.save({ ...current, ...patch });
    queryClient.setQueryData(engineKeys.settings, saved);
    return saved;
  };
  return { ...query, save };
}

export function MediaSettingsSection() {
  const s = useEngineSettings();
  if (s.isPending) return <LoadingState label="Einstellungen werden geladen…" />;
  if (s.isError) return <ErrorState error={s.error} onRetry={() => void s.refetch()} title="Einstellungen konnten nicht geladen werden" />;
  return (
    <>
      <p className="text-sm text-muted">Schnitt, Spracherkennung und KI laufen vollständig auf diesem Computer. Nichts davon wird in eine Cloud geschickt.</p>
      <FfmpegCard settings={s.data} save={s.save} />
      <WhisperCard settings={s.data} save={s.save} />
      <LocalAiCard settings={s.data} save={s.save} />
      <FoldersCard settings={s.data} save={s.save} />
    </>
  );
}

type CardProps = { settings: MediaSettings; save: (patch: Partial<MediaSettings>) => Promise<MediaSettings> };

/** Keeps a running job's progress and cancels it when the card unmounts. */
function useJobProgress() {
  const [progress, setProgress] = useState<number | null>(null);
  const job = useRef<Job<unknown> | null>(null);
  useEffect(() => () => job.current?.cancel(), []);
  return {
    progress,
    running: progress !== null,
    track: <T,>(j: Job<T>) => {
      job.current = j as Job<unknown>;
      setProgress(0);
      return j.promise.finally(() => {
        job.current = null;
        setProgress(null);
      });
    },
    onProgress: (fraction: number) => setProgress(fraction),
    cancel: () => job.current?.cancel(),
  };
}

// ---------------------------------------------------------------------------------------------------------
// ffmpeg
// ---------------------------------------------------------------------------------------------------------

const ORIGIN_LABEL = { configured: 'eigener Pfad', data_dir: 'von Fanout heruntergeladen', path: 'auf dem System installiert' } as const;

function FfmpegCard({ settings, save }: CardProps) {
  const { toast, fail } = useToast();
  const status = useQuery({ queryKey: engineKeys.ffmpeg, queryFn: media.ffmpegStatus, staleTime: 60_000 });
  const job = useJobProgress();
  const [path, setPath] = useState(settings.ffmpeg_path ?? '');
  const pathId = useId();

  const download = async () => {
    try {
      const result = await job.track(media.downloadFfmpeg((p) => job.onProgress(p.fraction)));
      queryClient.setQueryData(engineKeys.ffmpeg, result);
      toast({ tone: 'success', title: 'Video-Werkzeug installiert', description: result.version ? `Version ${result.version}` : undefined });
    } catch (err) {
      if (!isCanceled(err)) fail('Download fehlgeschlagen', err);
    }
  };

  const savePath = async () => {
    try {
      await save({ ffmpeg_path: path.trim() || null });
      await status.refetch();
      toast({ tone: 'success', title: 'Pfad gespeichert' });
    } catch (err) {
      fail('Pfad konnte nicht gespeichert werden', err);
    }
  };

  const data = status.data;
  return (
    <Card>
      <CardHeader
        title="Video-Werkzeug"
        meta="für Schnitt, Vorschau und Export"
        actions={data && <Badge tone={data.found ? 'success' : 'warning'}>{data.found ? 'Bereit' : 'Fehlt'}</Badge>}
      />
      <CardBody className="flex flex-col gap-3.5">
        {status.isPending ? (
          <LoadingState label="Wird gesucht…" />
        ) : status.isError ? (
          <ErrorState error={status.error} onRetry={() => void status.refetch()} />
        ) : data?.found ? (
          <KeyValue
            labelWidth={140}
            items={[
              ['Version', <span className="font-mono" title={data.path ?? undefined}>{data.version}</span>],
              ['Quelle', data.origin ? ORIGIN_LABEL[data.origin] : '–'],
            ]}
          />
        ) : (
          <Notice tone="warning">
            {data?.problem?.message ?? 'Das Video-Werkzeug fehlt noch.'}{' '}
            {data?.downloadable ? 'Fanout kann es einmalig herunterladen (ca. 100 MB).' : 'Bitte ffmpeg installieren und unten den Pfad angeben.'}
          </Notice>
        )}
        {job.running && (
          <div className="flex items-center gap-3">
            <Progress value={(job.progress ?? 0) * 100} className="flex-1" label="Download" />
            <span className="w-10 text-right font-mono text-xs text-muted">{Math.round((job.progress ?? 0) * 100)} %</span>
            <Button size="sm" onClick={job.cancel}>
              <X />
              Abbrechen
            </Button>
          </div>
        )}
        <div className="flex flex-wrap gap-2">
          {data && !data.found && data.downloadable && (
            <Button variant="primary" onClick={() => void download()} disabled={job.running}>
              {job.running ? <Spinner /> : <Download />}
              Herunterladen
            </Button>
          )}
          <Button onClick={() => void status.refetch()} disabled={status.isFetching || job.running}>
            {status.isFetching ? <Spinner /> : <RefreshCw />}
            Erneut prüfen
          </Button>
        </div>
        <Field label="Eigener Pfad (optional)" htmlFor={pathId} hint="ffmpeg" help="Nur nötig, wenn eine bestimmte Installation verwendet werden soll – Datei oder Ordner.">
          <div className="flex gap-2">
            <Input id={pathId} value={path} onChange={(e) => setPath(e.target.value)} placeholder="z. B. C:\\Programme\\ffmpeg\\bin" className="font-mono" />
            <Button onClick={() => void savePath()} disabled={(settings.ffmpeg_path ?? '') === path.trim()}>
              Speichern
            </Button>
          </div>
        </Field>
      </CardBody>
    </Card>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Whisper
// ---------------------------------------------------------------------------------------------------------

function WhisperCard({ settings, save }: CardProps) {
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const models = useQuery({ queryKey: engineKeys.models, queryFn: transcribe.models });
  const job = useJobProgress();
  const [downloading, setDownloading] = useState<string | null>(null);

  const download = async (id: string) => {
    setDownloading(id);
    try {
      const list = await job.track(transcribe.downloadModel(id, (p) => job.onProgress(p.fraction)));
      queryClient.setQueryData(engineKeys.models, list);
      if (!list.some((m) => m.id === settings.whisper_model && m.downloaded)) await save({ whisper_model: id });
      toast({ tone: 'success', title: 'Sprachmodell geladen' });
    } catch (err) {
      if (!isCanceled(err)) fail('Download fehlgeschlagen', err);
    } finally {
      setDownloading(null);
    }
  };

  const remove = async (id: string, label: string) => {
    const ok = await confirm({ title: `„${label}“ löschen?`, description: 'Das Modell wird von diesem Computer entfernt und kann jederzeit neu geladen werden.', confirmLabel: 'Löschen', danger: true });
    if (!ok) return;
    try {
      queryClient.setQueryData(engineKeys.models, await transcribe.deleteModel(id));
    } catch (err) {
      fail('Löschen fehlgeschlagen', err);
    }
  };

  const setDefault = (patch: Partial<MediaSettings>) => void save(patch).catch((err) => fail('Speichern fehlgeschlagen', err));

  return (
    <Card>
      <CardHeader title="Spracherkennung" meta="für automatische Untertitel und Schnittvorschläge" />
      {models.isPending ? (
        <LoadingState className="border-t border-line" />
      ) : models.isError ? (
        <ErrorState error={models.error} onRetry={() => void models.refetch()} className="border-t border-line" />
      ) : (
        <>
          {models.data.map((m) => (
            <CardRow key={m.id}>
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="flex items-center gap-2 font-semibold">
                  {m.label}
                  {m.downloaded && <Badge tone="success">geladen</Badge>}
                  {settings.whisper_model === m.id && <Badge tone="accent">Standard</Badge>}
                </span>
                <span className="text-xs text-muted">
                  {m.hint} · {formatBytes(m.size_bytes)}
                </span>
                {downloading === m.id && job.running && <Progress value={(job.progress ?? 0) * 100} className="mt-1.5" label={`Download ${m.label}`} />}
              </div>
              {downloading === m.id ? (
                <Button size="sm" onClick={job.cancel}>
                  <X />
                  Abbrechen
                </Button>
              ) : m.downloaded ? (
                <Button variant="ghost" size="icon" aria-label={`${m.label} löschen`} onClick={() => void remove(m.id, m.label)}>
                  <Trash2 />
                </Button>
              ) : (
                <Button size="sm" onClick={() => void download(m.id)} disabled={!!downloading}>
                  <Download />
                  Laden
                </Button>
              )}
            </CardRow>
          ))}
          <CardBody className="grid grid-cols-2 gap-3.5">
            <Field label="Standard-Modell">
              <Select
                value={settings.whisper_model}
                onChange={(v) => setDefault({ whisper_model: v })}
                options={models.data.map((m) => ({ value: m.id, label: m.downloaded ? m.label : `${m.label} (noch nicht geladen)` }))}
                aria-label="Standard-Modell"
              />
            </Field>
            <Field label="Sprache">
              <Select
                value={settings.whisper_language}
                onChange={(v) => setDefault({ whisper_language: v })}
                options={[{ value: 'auto', label: 'Automatisch erkennen' }, ...LANGUAGES.map((l) => ({ value: l.code, label: l.label }))]}
                aria-label="Sprache"
              />
            </Field>
          </CardBody>
        </>
      )}
    </Card>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Local AI
// ---------------------------------------------------------------------------------------------------------

function LocalAiCard({ settings, save }: CardProps) {
  const { toast, fail } = useToast();
  const [url, setUrl] = useState(settings.localai.base_url);
  const [allowRemote, setAllowRemote] = useState(settings.localai.allow_remote);
  const [testing, setTesting] = useState(false);
  const [health, setHealth] = useState<Health | null>(null);
  const [problem, setProblem] = useState<HubError | null>(null);
  const urlId = useId();
  const config = { ...settings.localai, base_url: url.trim() || DEFAULT_LOCAL_AI_URL, allow_remote: allowRemote };

  const test = async (quiet = false) => {
    setTesting(true);
    try {
      const h = await localAi.health(config);
      setHealth(h);
      setProblem(null);
      if (!quiet) toast({ tone: 'success', title: 'Verbindung steht', description: `${h.models.length} Modelle gefunden` });
    } catch (err) {
      setHealth(null);
      setProblem(err instanceof HubError ? err : new HubError(0, 'internal', errorMessage(err)));
    } finally {
      setTesting(false);
    }
  };

  // Check once when the section opens.
  useEffect(() => {
    void test(true);
  }, []);

  const changed = config.base_url !== settings.localai.base_url || allowRemote !== settings.localai.allow_remote;
  const saveAddress = async () => {
    try {
      await save({ localai: config });
      toast({ tone: 'success', title: 'Adresse gespeichert' });
      void test(true);
    } catch (err) {
      fail('Adresse konnte nicht gespeichert werden', err);
    }
  };

  const setModel = (model: string) => void save({ localai: { ...settings.localai, model } }).catch((err) => fail('Speichern fehlgeschlagen', err));
  const models = health?.models ?? [];
  const modelOptions = [...new Set([...models, settings.localai.model].filter(Boolean))].map((m) => ({
    value: m,
    label: models.includes(m) ? m : `${m} (nicht installiert)`,
  }));
  const notRunning = problem?.code === 'local_ai_not_running';

  return (
    <Card>
      <CardHeader
        title="Lokale KI"
        meta="für Texte, Hashtags, Kapitel und Highlights"
        actions={health ? <Badge tone="success">Verbunden</Badge> : problem ? <Badge tone="warning">Nicht erreichbar</Badge> : null}
      />
      <CardBody className="flex flex-col gap-3.5">
        <Field
          label="Adresse"
          htmlFor={urlId}
          help="Ollama läuft normalerweise unter der voreingestellten Adresse. LM Studio und andere kompatible Programme funktionieren genauso."
        >
          <div className="flex gap-2">
            <Input id={urlId} value={url} onChange={(e) => setUrl(e.target.value)} placeholder={DEFAULT_LOCAL_AI_URL} className="font-mono" />
            <Button onClick={() => void test()} disabled={testing}>
              {testing ? <Spinner /> : <PlugZap />}
              Verbindung testen
            </Button>
            {changed && (
              <Button variant="primary" onClick={() => void saveAddress()}>
                Speichern
              </Button>
            )}
          </div>
        </Field>
        <SwitchField
          label="Rechner im Netzwerk erlauben"
          help="Nur einschalten, wenn die KI bewusst auf einem anderen eigenen Rechner läuft."
          checked={allowRemote}
          onChange={setAllowRemote}
        />
        {problem && (
          <Notice tone="warning">
            <span title={problem.detail}>{problem.message}</span>
            {notRunning && (
              <span className="mt-1.5 block">
                So geht’s: Ollama installieren, starten und einmal ein Modell laden, z. B. <span className="font-mono">ollama pull qwen2.5:7b-instruct</span>.{' '}
                <Button variant="ghost" size="sm" onClick={() => void openUrl('https://ollama.com/download')}>
                  <ExternalLink />
                  Ollama herunterladen
                </Button>
              </span>
            )}
          </Notice>
        )}
        <Field label="Modell" help={health && !health.model_available ? 'Das gewählte Modell ist auf dem Server nicht installiert.' : undefined}>
          <Select value={settings.localai.model || null} onChange={setModel} options={modelOptions} placeholder="Modell wählen…" disabled={modelOptions.length === 0} aria-label="Modell" />
        </Field>
        {health && health.model_available && (
          <span className="flex items-center gap-1.5 text-xs text-success">
            <CircleCheck className="size-3.5" aria-hidden="true" />
            Bereit
          </span>
        )}
      </CardBody>
    </Card>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Media folders
// ---------------------------------------------------------------------------------------------------------

function FoldersCard({ settings, save }: CardProps) {
  const { fail } = useToast();
  const add = async () => {
    const picked = await open({ directory: true, multiple: false, title: 'Medienordner freigeben' });
    if (typeof picked !== 'string') return;
    try {
      await save({ media_folders: [...settings.media_folders, picked] });
    } catch (err) {
      fail('Ordner konnte nicht freigegeben werden', err);
    }
  };
  const remove = (folder: string) => void save({ media_folders: settings.media_folders.filter((f) => f !== folder) }).catch((err) => fail('Entfernen fehlgeschlagen', err));

  return (
    <Card>
      <CardHeader
        title="Freigegebene Medienordner"
        actions={
          <Button onClick={() => void add()}>
            <FolderPlus />
            Ordner hinzufügen
          </Button>
        }
      />
      <CardBody className="text-xs text-muted">
        Projekte aus dem Team dürfen nur Dateien aus diesen Ordnern verwenden – so kann niemand über ein geteiltes Projekt beliebige Dateien von deinem Computer
        einbinden. Dateien, die du selbst im Editor auswählst, sind immer erlaubt.
      </CardBody>
      {settings.media_folders.length === 0 ? (
        <CardRow className="text-xs text-muted">Noch kein Ordner freigegeben.</CardRow>
      ) : (
        settings.media_folders.map((f) => (
          <CardRow key={f}>
            <span className="min-w-0 flex-1 truncate font-mono text-xs" title={f}>
              {f}
            </span>
            <Button variant="ghost" size="icon" aria-label={`${f} entfernen`} onClick={() => remove(f)}>
              <Trash2 />
            </Button>
          </CardRow>
        ))
      )}
    </Card>
  );
}
