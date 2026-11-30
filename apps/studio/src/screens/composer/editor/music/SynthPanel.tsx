/**
 * "Musik erzeugen": background music from a style preset, fitted to the video. Render → listen → "In Projekt
 * übernehmen" (audio track, ducking when the video has speech, saved to the asset library). "Erweitert" shows
 * the song text for fine-tuning (by hand or by Claude through the CLI/MCP) and the beat grid on the timeline.
 */
import { Button } from '@fanout/ui/components/button';
import { Progress } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { convertFileSrc } from '@tauri-apps/api/core';
import { Check, Dices, FileText, Flag, Play, Square } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { SwitchField } from '../../../../components/ui';
import { isCanceled, type Job } from '../../../../lib/engine';
import { errorMessage, files } from '../../../../lib/hub';
import { timelineMs } from '../../../../lib/project';
import { KEYS, PRESET_LABEL, SCALE_LABEL, presetName, synth, type MusicRender, type Scale, type SongProblem, type SongView } from '../../../../lib/synth';
import { useUploads } from '../../../../lib/uploads';
import { useEditor } from '../EditorContext';
import { addMarkers, removeMarkers } from '../markers';
import { clampToTimeline } from '../ops';
import { Hint, PanelSection, SliderRow, formatPercent, formatSeconds } from '../panels/common';
import { beatMarkers, placeGrid } from './beatSync';
import { SongEditor } from './SongEditor';
import { hasSpeech, musicTrack, rememberSong, replaceTrack, saveToLibrary, songFor } from './shared';

type Settings = {
  preset: string;
  fit: boolean;
  seconds: number;
  bpm: number | null;
  key: string | null;
  scale: Scale | null;
  intensity: number;
  variation: number;
};

/** Panel state survives switching tabs (per post). */
const memory = new Map<string, { settings: Settings; text: string | null; edited: boolean; render: MusicRender | null }>();

export function SynthPanel() {
  const ed = useEditor();
  const { project, update, readOnly, post, analysisFor } = ed;
  const { toast, fail } = useToast();
  const uploads = useUploads();
  const total = timelineMs(project);
  const presets = useQuery({ queryKey: ['synth', 'presets'], queryFn: synth.presets, staleTime: Infinity });
  const saved = memory.get(post.id);
  const [settings, setSettings] = useState<Settings>(
    saved?.settings ?? { preset: 'pop_corporate', fit: true, seconds: Math.max(5, Math.round(total / 1000)), bpm: null, key: null, scale: null, intensity: 0.6, variation: 0 },
  );
  const [song, setSong] = useState<SongView | null>(null);
  const [text, setText] = useState<string | null>(saved?.text ?? null);
  const [edited, setEdited] = useState(saved?.edited ?? false);
  const [problems, setProblems] = useState<SongProblem[]>([]);
  const [render, setRender] = useState<MusicRender | null>(saved?.render ?? null);
  const [progress, setProgress] = useState<number | null>(null);
  const [advanced, setAdvanced] = useState(false);
  const [adding, setAdding] = useState(false);
  const job = useRef<Job<MusicRender> | null>(null);
  const preset = presets.data?.find((p) => p.id === settings.preset);
  const seconds = settings.fit ? Math.max(1, total / 1000) : settings.seconds;
  const speech = useMemo(() => hasSpeech(project.video ?? [], analysisFor), [project.video, analysisFor]);
  const generatedTracks = (project.audio ?? []).filter((a) => a.role !== 'sfx' && songFor(a));
  const [src, setSrc] = useState<string | null>(null);

  useEffect(() => {
    memory.set(post.id, { settings, text, edited, render });
  }, [post.id, settings, text, edited, render]);

  // A new song text whenever the settings change (unless the user edited the text by hand).
  useEffect(() => {
    if (edited) return;
    let current = true;
    synth
      .instantiate(settings.preset, {
        seconds: Math.min(600, Math.max(1, seconds)),
        bpm: settings.bpm,
        key: settings.key,
        scale: settings.scale,
        intensity: settings.intensity,
        variation: settings.variation,
      })
      .then((v) => {
        if (!current) return;
        setSong(v);
        setText(v.text);
        setProblems([]);
      })
      .catch((err) => current && setProblems([{ line: null, column: null, message: errorMessage(err), detail: '' }]));
    return () => {
      current = false;
    };
  }, [settings, seconds, edited]);

  // Hand-edited text: check it (debounced) and show problems inline.
  useEffect(() => {
    if (!edited || text === null) return;
    const t = setTimeout(() => {
      void synth.check(text).then((c) => {
        setProblems(c.problems);
        if (c.song) setSong(c.song);
      });
    }, 350);
    return () => clearTimeout(t);
  }, [text, edited]);

  useEffect(() => {
    if (!render) return setSrc(null);
    let current = true;
    void files
      .registerLocal(render.path, 'restricted')
      .then(() => current && setSrc(convertFileSrc(render.path)))
      .catch(() => current && setSrc(null));
    return () => {
      current = false;
    };
  }, [render]);

  useEffect(() => () => job.current?.cancel(), []);

  const set = (patch: Partial<Settings>) => {
    setSettings((s) => ({ ...s, ...patch }));
    setRender(null);
  };

  const start = async () => {
    if (!text) return;
    setProgress(0);
    setRender(null);
    // A hand-edited song keeps its own length unless "fit" is on.
    const j = synth.render(text, edited && settings.fit ? seconds : null, (p) => setProgress(p.fraction));
    job.current = j;
    try {
      setRender(await j.promise);
    } catch (err) {
      if (!isCanceled(err)) fail('Musik konnte nicht erzeugt werden', err);
    } finally {
      job.current = null;
      setProgress(null);
    }
  };

  const apply = async (replaceId: string | null) => {
    if (!render || !text) return;
    setAdding(true);
    const title = `${preset ? presetName(preset) : 'Musik'}${settings.variation ? ` ${settings.variation}` : ''}`;
    try {
      let source: { kind: 'asset'; id: string } | { kind: 'path'; path: string } = { kind: 'path', path: render.path };
      let inLibrary = false;
      try {
        const asset = await saveToLibrary(uploads, render.path, title, render.duration_ms, edited ? null : settings.preset);
        source = { kind: 'asset', id: asset.id };
        inLibrary = true;
      } catch (err) {
        if ((err as { code?: string })?.code === 'canceled') return;
        // Offline or no upload permission: keep the local file, the project still works on this computer.
      }
      const track = musicTrack(source, total, render.duration_ms, speech);
      const id = replaceId ?? track.id!;
      const keys = [id, source.kind === 'asset' ? `asset:${source.id}` : `path:${source.path}`];
      rememberSong(keys, { text, preset: edited ? null : settings.preset, grid: render.grid, path: render.path, title });
      update((p) => clampToTimeline(replaceTrack(p, replaceId, { ...track, id })));
      toast({
        tone: 'success',
        title: replaceId ? 'Musik ersetzt' : 'Musik hinzugefügt',
        description: inLibrary ? 'Auch in der Asset-Bibliothek gespeichert.' : 'Nur auf diesem Computer – die Bibliothek war nicht erreichbar.',
      });
    } finally {
      setAdding(false);
    }
  };

  const showBeats = () => {
    const track = generatedTracks[0];
    const s = track && songFor(track);
    const grid = s ? placeGrid(s.grid, track) : song ? placeGrid(song.grid, { start_ms: 0, out_ms: song.grid.duration_ms }) : null;
    if (!grid) return;
    update((p) => addMarkers(p, beatMarkers(grid, timelineMs(p)), { origin: 'music', replace: true }));
  };
  const hasBeatMarkers = (project.markers ?? []).some((m) => m.kind === 'beat' && m.origin === 'music');

  const presetOptions = (presets.data ?? []).map((p) => ({ value: p.id, label: presetName(p) }));
  const keyOptions = [{ value: '-', label: `Wie Stil (${preset?.key ?? '–'})` }, ...KEYS.map((k) => ({ value: k, label: k }))];
  const scaleOptions = [{ value: '-', label: 'Wie Stil' }, ...Object.entries(SCALE_LABEL).map(([value, label]) => ({ value, label: label! }))];

  return (
    <>
      <PanelSection title="Musik erzeugen">
        <Hint>Musik wird auf diesem Computer erzeugt – ohne Lizenzfragen. Sie passt sich der Länge des Videos an.</Hint>
        <Select value={settings.preset} onChange={(preset) => set({ preset })} options={presetOptions} aria-label="Stil" disabled={readOnly} />
        {preset && <Hint>{PRESET_LABEL[preset.id]?.hint ?? preset.description}</Hint>}
        <SwitchField label="Länge wie das Video" checked={settings.fit} onChange={(fit) => set({ fit })} disabled={readOnly} help={settings.fit ? formatSeconds(total) : undefined} />
        {!settings.fit && <SliderRow label="Länge" value={settings.seconds} min={5} max={600} step={1} format={(v) => formatSeconds(v * 1000)} disabled={readOnly} onChange={(v) => set({ seconds: v })} />}
        <SliderRow
          label="Tempo"
          value={settings.bpm ?? preset?.bpm ?? 120}
          min={60}
          max={180}
          step={1}
          format={(v) => `${Math.round(v)} BPM`}
          disabled={readOnly}
          onChange={(v) => set({ bpm: v })}
        />
        <div className="grid grid-cols-2 gap-2">
          <Select value={settings.key ?? '-'} onChange={(k) => set({ key: k === '-' ? null : k })} options={keyOptions} aria-label="Tonart" disabled={readOnly} />
          <Select value={settings.scale ?? '-'} onChange={(s) => set({ scale: s === '-' ? null : (s as Scale) })} options={scaleOptions} aria-label="Tongeschlecht" disabled={readOnly} />
        </div>
        <SliderRow label="Intensität" value={settings.intensity} min={0} max={1} step={0.05} format={formatPercent} disabled={readOnly} onChange={(v) => set({ intensity: v })} />
        <div className="flex items-center gap-2">
          <span className="text-xs text-muted">Variante {settings.variation + 1}</span>
          <Button size="sm" className="ml-auto" disabled={readOnly} onClick={() => set({ variation: settings.variation + 1 })} title="Andere Basslinie, Akkorde und Melodie im selben Stil">
            <Dices />
            Neu würfeln
          </Button>
        </div>
        {edited && (
          <Notice tone="info" action={<Button size="sm" onClick={() => { setEdited(false); setRender(null); }}>Zurücksetzen</Button>}>
            Der Songtext wurde von Hand geändert – Stil und Regler wirken erst nach „Zurücksetzen“.
          </Notice>
        )}
        {progress !== null ? (
          <div className="flex items-center gap-2">
            <Progress value={progress * 100} className="flex-1" label="Musik wird erzeugt" />
            <Button size="sm" variant="ghost" onClick={() => job.current?.cancel()}>
              <Square />
              Abbrechen
            </Button>
          </div>
        ) : (
          <Button variant={render ? 'default' : 'primary'} disabled={readOnly || !text || problems.length > 0} onClick={() => void start()}>
            <Play />
            {render ? 'Neu erzeugen' : 'Erzeugen und anhören'}
          </Button>
        )}
      </PanelSection>

      {render && (
        <PanelSection title="Anhören">
          {src ? <audio controls src={src} className="w-full" aria-label="Erzeugte Musik" /> : <Hint>Die Vorschau wird vorbereitet…</Hint>}
          <Hint>
            {formatSeconds(render.duration_ms)} · {Math.round(render.grid.bpm)} BPM · {render.grid.bars_ms.length} Takte
            {speech ? ' · Wird bei Sprache automatisch leiser' : ''}
          </Hint>
          <Button variant="primary" disabled={readOnly || adding} onClick={() => void apply(null)}>
            <Check />
            In Projekt übernehmen
          </Button>
          {generatedTracks.length > 0 && (
            <Button disabled={readOnly || adding} onClick={() => void apply(generatedTracks[0]!.id!)}>
              Erzeugte Musik im Projekt ersetzen
            </Button>
          )}
        </PanelSection>
      )}

      <PanelSection
        title="Erweitert"
        actions={
          <Button size="sm" variant="ghost" onClick={() => setAdvanced((v) => !v)} aria-expanded={advanced}>
            <FileText />
            {advanced ? 'Ausblenden' : 'Songtext'}
          </Button>
        }
      >
        {advanced ? (
          <>
            <Hint>Jede Zeile beschreibt einen Teil des Stücks (Abschnitte, Spuren, Muster). Änderungen werden sofort geprüft. Auch Claude kann diesen Text über „Mit Claude verbinden“ bearbeiten.</Hint>
            <SongEditor
              value={text ?? ''}
              problems={problems}
              disabled={readOnly}
              onChange={(v) => {
                setText(v);
                setEdited(true);
                setRender(null);
              }}
            />
          </>
        ) : (
          <Hint>Den Songtext ansehen und Feinheiten ändern – Muster, Instrumente, Abschnitte.</Hint>
        )}
        <div className="flex items-center gap-2">
          <Button size="sm" disabled={readOnly || (!song && generatedTracks.length === 0)} onClick={showBeats} title="Beats als Marker, Taktanfänge hervorgehoben">
            <Flag />
            {hasBeatMarkers ? 'Beats aktualisieren' : 'Beats auf der Zeitleiste'}
          </Button>
          {hasBeatMarkers && (
            <Button size="sm" variant="ghost" disabled={readOnly} onClick={() => update((p) => removeMarkers(p, (m) => m.kind === 'beat' && m.origin === 'music'))}>
              Ausblenden
            </Button>
          )}
        </div>
      </PanelSection>
    </>
  );
}
