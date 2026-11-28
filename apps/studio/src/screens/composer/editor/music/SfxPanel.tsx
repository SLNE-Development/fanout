/**
 * "Soundeffekte": riser/impact/whoosh at cuts and where text appears, rendered by the synth into one stem and
 * added as an audio track (role `sfx`). When cuts or text change, the stem is rebuilt (automatically while
 * this panel is open, or with one click).
 */
import { Button } from '@fanout/ui/components/button';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { useToast } from '@fanout/ui/components/toast';
import { RefreshCw, Sparkles, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { SwitchField } from '../../../../components/ui';
import { timelineMs } from '../../../../lib/project';
import { SFX_LABEL, synth, type SfxKind } from '../../../../lib/synth';
import { useEditor } from '../EditorContext';
import { clampToTimeline } from '../ops';
import { Hint, PanelSection, SliderRow, formatPercent } from '../panels/common';
import { cutTimes, soundDesignKey, soundDesignMarkers, type SoundDesignOptions } from './beatSync';
import { musicTrack, rememberSfx, replaceTrack, sfxSettingsFor } from './shared';

const NONE = 'none';
const kindOptions = [{ value: NONE, label: 'Keiner' }, ...(Object.entries(SFX_LABEL) as [SfxKind, string][]).map(([value, label]) => ({ value, label }))];

const DEFAULTS: SoundDesignOptions = { cut: 'whoosh', text: 'impact', riserToDrop: true, intensity: 0.5 };

export function SfxPanel() {
  const ed = useEditor();
  const { project, update, readOnly, analysisFor } = ed;
  const { fail } = useToast();
  const sfxTrack = (project.audio ?? []).find((a) => a.role === 'sfx' && a.id?.startsWith('sfx'));
  const stored = sfxTrack?.id ? sfxSettingsFor(sfxTrack.id) : null;
  const [opts, setOpts] = useState<SoundDesignOptions>((stored?.options as SoundDesignOptions | undefined) ?? DEFAULTS);
  const [auto, setAuto] = useState(true);
  const [busy, setBusy] = useState(false);
  const total = timelineMs(project);
  const key = soundDesignKey(project, opts);
  const outdated = !!sfxTrack && stored?.key !== key;
  const cuts = cutTimes(project.video ?? []);
  const running = useRef(false);

  /** The cut with the biggest jump in loudness is the "drop" (gets a riser). */
  const dropCut = useCallback(() => {
    let best: number | null = null;
    let bestScore = -1;
    const clips = project.video ?? [];
    cuts.forEach((t, i) => {
      const next = clips[i + 1];
      const a = next && analysisFor(next.source)?.energy;
      if (!a || !next) return;
      const idx = Math.min(a.normalized.length - 1, Math.max(0, Math.round(next.in_ms / a.hop_ms)));
      const v = a.normalized[idx] ?? 0;
      if (v > bestScore) {
        bestScore = v;
        best = t;
      }
    });
    return best ?? (cuts.length ? cuts[Math.floor(cuts.length * 0.6)]! : null);
  }, [cuts, project.video, analysisFor]);

  const generate = useCallback(async () => {
    if (running.current || total < 500) return;
    running.current = true;
    setBusy(true);
    try {
      const markers = soundDesignMarkers(cuts, project.overlays ?? [], total, opts, opts.riserToDrop ? dropCut() : null);
      if (!markers.length) {
        if (sfxTrack) update((p) => ({ ...p, audio: (p.audio ?? []).filter((a) => a.id !== sfxTrack.id) }));
        return;
      }
      const out = await synth.sfx(markers, total, 7);
      const track = musicTrack({ kind: 'path', path: out.path }, total, total, false, 'sfx');
      const id = sfxTrack?.id ?? track.id!;
      rememberSfx(id, { key, options: opts });
      update((p) => clampToTimeline(replaceTrack(p, sfxTrack?.id ?? null, { ...track, id, gain_db: sfxTrack?.gain_db ?? track.gain_db })), { coalesce: 'sfx-stem' });
    } catch (err) {
      fail('Soundeffekte konnten nicht erzeugt werden', err);
    } finally {
      running.current = false;
      setBusy(false);
    }
  }, [cuts, project.overlays, total, opts, dropCut, sfxTrack, key, update, fail]);

  // Keep the stem in step with the cuts while the panel is open.
  useEffect(() => {
    if (!auto || readOnly || !outdated) return;
    const t = setTimeout(() => void generate(), 800);
    return () => clearTimeout(t);
  }, [auto, readOnly, outdated, generate]);

  const set = (patch: Partial<SoundDesignOptions>) => setOpts((o) => ({ ...o, ...patch }));

  return (
    <PanelSection
      title="Soundeffekte"
      actions={
        sfxTrack && (
          <Button size="icon-sm" variant="danger" aria-label="Soundeffekte entfernen" disabled={readOnly} onClick={() => update((p) => ({ ...p, audio: (p.audio ?? []).filter((a) => a.id !== sfxTrack.id) }))}>
            <Trash2 />
          </Button>
        )
      }
    >
      <Hint>Geräusche an jedem Schnitt und wenn Text erscheint – erzeugt auf diesem Computer.</Hint>
      <label className="flex items-center gap-2 text-xs">
        <span className="w-28 text-muted">An Schnitten</span>
        <Select className="flex-1" value={opts.cut ?? NONE} onChange={(v) => set({ cut: v === NONE ? null : (v as SfxKind) })} options={kindOptions} aria-label="Effekt an Schnitten" disabled={readOnly} />
      </label>
      <label className="flex items-center gap-2 text-xs">
        <span className="w-28 text-muted">Bei Texteinblendung</span>
        <Select className="flex-1" value={opts.text ?? NONE} onChange={(v) => set({ text: v === NONE ? null : (v as SfxKind) })} options={kindOptions} aria-label="Effekt bei Text" disabled={readOnly} />
      </label>
      <SwitchField label="Spannung vor dem Höhepunkt aufbauen" checked={opts.riserToDrop} onChange={(riserToDrop) => set({ riserToDrop })} disabled={readOnly} />
      <SliderRow label="Intensität" value={opts.intensity} min={0} max={1} step={0.05} format={formatPercent} disabled={readOnly} onChange={(intensity) => set({ intensity })} />
      <SwitchField label="Bei neuen Schnitten automatisch anpassen" checked={auto} onChange={setAuto} disabled={readOnly} />
      {outdated && !auto && <Notice tone="info">Die Schnitte haben sich geändert – die Effekte passen nicht mehr genau.</Notice>}
      <Button variant={sfxTrack ? 'default' : 'primary'} disabled={readOnly || busy || cuts.length === 0} onClick={() => void generate()}>
        {sfxTrack ? <RefreshCw /> : <Sparkles />}
        {busy ? 'Wird erzeugt…' : sfxTrack ? 'Neu erzeugen' : 'Effekte hinzufügen'}
      </Button>
      {cuts.length === 0 && <Hint>Das Video hat noch keine Schnitte.</Hint>}
      {sfxTrack && <Hint>{cuts.length} Schnitte · Lautstärke unter „Musik“ einstellbar.</Hint>}
    </PanelSection>
  );
}
