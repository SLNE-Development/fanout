/**
 * Subtitle look in the brand design: presets (shipped + saved as Studio setting), per-channel default, font
 * from the asset library or this computer, sizes, colours, outline/shadow/box, position, line limits and the
 * word animation.
 */
import { Button } from '@fanout/ui/components/button';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Dialog } from '@fanout/ui/components/dialog';
import { Input } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { ErrorState, LoadingState } from '@fanout/ui/components/state';
import { Switch } from '@fanout/ui/components/switch';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { open } from '@tauri-apps/plugin-dialog';
import { FolderOpen, Save, Star, Trash2, Type } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { ChannelLabel } from '../../../../../components/ui';
import { settings as engineSettings, transcribe } from '../../../../../lib/engine';
import { hub, type Asset } from '../../../../../lib/hub';
import { fileName } from '../../../../../lib/media';
import type { KaraokeMode, MediaSource, SubtitlePosition, SubtitleStyle } from '../../../../../lib/project';
import { rememberName } from '../../resolve';
import { formatPercent, Hint, PanelSection, SliderRow } from '../common';
import { regroupCues } from './cues';
import { channelSubtitleStyle, useSubtitlePresets } from './presets';
import { joinColor, KARAOKE_LABEL, scaledPreset, splitColor, SYSTEM_FONTS, toProjectStyle, fullStyle } from './style';
import { useSubtitles } from './useSubtitles';

const POSITIONS: { value: SubtitlePosition; label: string }[] = [
  { value: 'top', label: 'Oben' },
  { value: 'center', label: 'Mitte' },
  { value: 'bottom', label: 'Unten' },
];

const px = (v: number) => `${Math.round(v)} px`;

function ColorRow({ label, value, onChange, alpha, disabled }: { label: string; value: string; onChange: (v: string) => void; alpha?: boolean; disabled?: boolean }) {
  const { hex, alpha: a } = splitColor(value);
  return (
    <div className="flex items-center gap-2 text-xs">
      <span className="w-24 shrink-0 text-muted">{label}</span>
      <input
        type="color"
        aria-label={label}
        value={hex.toLowerCase()}
        disabled={disabled}
        onChange={(e) => onChange(joinColor(e.target.value, a))}
        className="h-6 w-9 cursor-pointer rounded-[3px] border border-line bg-transparent p-0"
      />
      <span className="font-mono text-micro text-muted">{hex}</span>
      {alpha && (
        <select
          aria-label={`${label}: Deckkraft`}
          className="ml-auto rounded-[3px] border border-line bg-surface-sunken px-1 text-micro"
          value={String(Math.round(a * 4) / 4)}
          disabled={disabled}
          onChange={(e) => onChange(joinColor(hex, Number(e.target.value)))}
        >
          {[1, 0.75, 0.5, 0.25].map((v) => (
            <option key={v} value={String(v)}>
              {formatPercent(v)}
            </option>
          ))}
        </select>
      )}
    </div>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-2 text-xs">
      <span className="text-muted">{label}</span>
      {children}
    </div>
  );
}

export function StyleSection() {
  const { ed, subs, style, patchStyle, setCues } = useSubtitles();
  const { readOnly, project, post } = ed;
  const presets = useSubtitlePresets();
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const [presetName, setPresetName] = useState('');
  const [fontPicker, setFontPicker] = useState(false);
  if (!subs?.cues?.length) return null;

  const current = presets.all.find((p) => JSON.stringify(toProjectStyle(fullStyle(scaledPreset(p, project.canvas)))) === JSON.stringify(toProjectStyle(style)));
  const set = (patch: Partial<SubtitleStyle>, coalesce?: string) => patchStyle(patch, coalesce);

  const applyPreset = (id: string) => {
    const p = presets.all.find((x) => x.id === id);
    if (p) ed.update((proj) => ({ ...proj, subtitles: { ...(proj.subtitles ?? {}), style: scaledPreset(p, proj.canvas) } }));
  };

  const savePreset = async () => {
    const name = presetName.trim();
    if (!name) return;
    try {
      await presets.savePreset(name, toProjectStyle(style));
      setPresetName('');
      toast({ tone: 'success', title: `Stil „${name}“ gespeichert`, description: 'Er steht in allen Projekten zur Auswahl.' });
    } catch (err) {
      fail('Stil konnte nicht gespeichert werden', err);
    }
  };

  const removePreset = async () => {
    if (!current || current.builtin) return;
    if (!(await confirm({ title: `Stil „${current.name}“ löschen?`, confirmLabel: 'Löschen', danger: true }))) return;
    await presets.removePreset(current.id).catch((err) => fail('Löschen fehlgeschlagen', err));
  };

  const setChannelDefault = async (channelId: string) => {
    try {
      await presets.setChannelStyle(channelId, toProjectStyle(style));
      toast({ tone: 'success', title: 'Als Standard gespeichert', description: 'Neue Untertitel für diesen Kanal bekommen diesen Stil.' });
    } catch (err) {
      fail('Standard konnte nicht gespeichert werden', err);
    }
  };

  return (
    <PanelSection title="Stil">
      <div className="flex items-center gap-1.5">
        <Select
          aria-label="Vorlage"
          className="min-w-0 flex-1"
          value={current?.id ?? 'custom'}
          onChange={(v) => v !== 'custom' && applyPreset(v)}
          disabled={readOnly}
          options={[
            ...(current ? [] : [{ value: 'custom', label: 'Eigener Stil' }]),
            ...presets.all.map((p) => ({ value: p.id, label: p.builtin ? p.name : `${p.name} (gespeichert)` })),
          ]}
        />
        {current && !current.builtin && (
          <Button size="icon-sm" variant="ghost" aria-label="Gespeicherten Stil löschen" title="Gespeicherten Stil löschen" onClick={() => void removePreset()}>
            <Trash2 />
          </Button>
        )}
      </div>

      <div className="flex items-center gap-2 text-xs">
        <span className="w-24 shrink-0 text-muted">Schrift</span>
        <Select
          aria-label="Schrift"
          className="min-w-0 flex-1"
          value={style.font_source ? `file:${style.font}` : style.font}
          disabled={readOnly}
          onChange={(v) => !v.startsWith('file:') && set({ font: v, font_source: null })}
          options={[
            ...(style.font_source ? [{ value: `file:${style.font}`, label: `${style.font} (Datei)` }] : []),
            ...(!style.font_source && !SYSTEM_FONTS.includes(style.font) ? [{ value: style.font, label: style.font }] : []),
            ...SYSTEM_FONTS.map((f) => ({ value: f, label: f })),
          ]}
        />
        <Button size="icon-sm" variant="ghost" aria-label="Schrift aus der Bibliothek oder von diesem Computer" title="Schrift aus der Bibliothek oder von diesem Computer" onClick={() => setFontPicker(true)} disabled={readOnly}>
          <Type />
        </Button>
      </div>
      <SliderRow label="Schriftgröße" value={style.font_size} min={20} max={Math.round(project.canvas.height / 8)} step={1} format={px} disabled={readOnly} onChange={(v) => set({ font_size: v }, 'sub-size')} />
      <div className="flex gap-3 text-xs">
        <label className="flex items-center gap-1.5">
          <Switch checked={style.bold} onCheckedChange={(v) => set({ bold: v })} disabled={readOnly} />
          Fett
        </label>
        <label className="flex items-center gap-1.5">
          <Switch checked={style.uppercase} onCheckedChange={(v) => set({ uppercase: v })} disabled={readOnly} />
          Großbuchstaben
        </label>
      </div>

      <ColorRow label="Text" value={style.primary_color} onChange={(v) => set({ primary_color: v }, 'sub-color')} disabled={readOnly} />
      <ColorRow label="Hervorhebung" value={style.highlight_color} onChange={(v) => set({ highlight_color: v }, 'sub-hl')} disabled={readOnly} />
      <Row label="Animation">
        <Select
          aria-label="Animation"
          className="w-52"
          value={style.karaoke_mode}
          disabled={readOnly}
          onChange={(v: KaraokeMode) => set({ karaoke_mode: v, karaoke: v !== 'none' })}
          options={(Object.keys(KARAOKE_LABEL) as KaraokeMode[]).map((k) => ({ value: k, label: KARAOKE_LABEL[k] }))}
        />
      </Row>

      <label className="flex items-center gap-1.5 text-xs">
        <Switch checked={style.background_box} onCheckedChange={(v) => set({ background_box: v })} disabled={readOnly} />
        Kasten hinter dem Text
      </label>
      {style.background_box ? (
        <>
          <ColorRow label="Kasten" value={style.back_color} onChange={(v) => set({ back_color: v }, 'sub-box')} alpha disabled={readOnly} />
          <SliderRow label="Innenabstand" value={style.outline_width} min={0} max={40} step={1} format={px} disabled={readOnly} onChange={(v) => set({ outline_width: v }, 'sub-ow')} />
        </>
      ) : (
        <>
          <ColorRow label="Kontur" value={style.outline_color} onChange={(v) => set({ outline_color: v }, 'sub-oc')} disabled={readOnly} />
          <SliderRow label="Konturstärke" value={style.outline_width} min={0} max={20} step={0.5} format={px} disabled={readOnly} onChange={(v) => set({ outline_width: v }, 'sub-ow')} />
          <SliderRow label="Schatten" value={style.shadow} min={0} max={20} step={0.5} format={px} disabled={readOnly} onChange={(v) => set({ shadow: v }, 'sub-shadow')} />
          {style.shadow > 0 && <ColorRow label="Schattenfarbe" value={style.back_color} onChange={(v) => set({ back_color: v }, 'sub-box')} alpha disabled={readOnly} />}
        </>
      )}

      <Row label="Position">
        <Segmented name="sub-position" label="Position" value={style.position} onChange={(v) => set({ position: v })} options={POSITIONS} />
      </Row>
      {style.position !== 'center' && (
        <SliderRow label="Abstand zum Rand" value={style.margin_v} min={0} max={0.45} step={0.005} format={formatPercent} disabled={readOnly} onChange={(v) => set({ margin_v: v }, 'sub-margin')} />
      )}
      <Row label="Zeilen je Einblendung">
        <Segmented
          name="sub-lines"
          label="Zeilen je Einblendung"
          value={String(style.max_lines) as '1' | '2' | '3'}
          onChange={(v) => set({ max_lines: Number(v) }, 'sub-lines')}
          options={(['1', '2', '3'] as const).map((v) => ({ value: v, label: v }))}
        />
      </Row>
      <SliderRow label="Zeichen je Zeile" value={style.max_chars_per_line} min={8} max={60} step={1} format={(v) => String(v)} disabled={readOnly} onChange={(v) => set({ max_chars_per_line: v }, 'sub-chars')} />
      <Hint>
        Längere Untertitel teilt Fanout im Video automatisch auf.{' '}
        <Button size="sm" variant="link" disabled={readOnly} onClick={() => setCues((c) => regroupCues(c, { maxChars: style.max_chars_per_line, maxLines: style.max_lines }))}>
          Liste jetzt anpassen
        </Button>
      </Hint>

      <div className="flex items-center gap-1.5">
        <Input placeholder="Name für diesen Stil" value={presetName} onChange={(e) => setPresetName(e.target.value)} aria-label="Name für diesen Stil" className="min-w-0 flex-1" />
        <Button size="sm" onClick={() => void savePreset()} disabled={!presetName.trim() || !presets.settings.data}>
          <Save />
          Speichern
        </Button>
      </div>
      {post.targets.length > 0 && (
        <div className="flex flex-col gap-1">
          {post.targets.map((t) => (
            <div key={t.id} className="flex items-center gap-2 text-xs">
              <ChannelLabel channel={t.channel} className="min-w-0 flex-1" />
              {channelSubtitleStyle(presets.settings.data, t.channel.id) && <span className="text-micro text-muted">hat Standard</span>}
              <Button size="sm" onClick={() => void setChannelDefault(t.channel.id)} disabled={!presets.settings.data} title="Diesen Stil für neue Untertitel des Kanals verwenden">
                <Star />
                Als Standard
              </Button>
            </div>
          ))}
        </div>
      )}
      <FontPicker
        open={fontPicker}
        onOpenChange={setFontPicker}
        onPick={(source, family) => {
          set({ font: family, font_source: source });
          setFontPicker(false);
        }}
      />
    </PanelSection>
  );
}

const FONT_EXT = ['ttf', 'otf'];

function assetFileName(a: Asset): string {
  if (/\.(ttf|otf|ttc)$/i.test(a.name)) return a.name;
  return `${a.name}.${a.content_type.includes('otf') ? 'otf' : 'ttf'}`;
}

/** Picks a font file from the asset library (kind font) or from this computer and reads its family name. */
function FontPicker({ open: isOpen, onOpenChange, onPick }: { open: boolean; onOpenChange: (o: boolean) => void; onPick: (source: MediaSource, family: string) => void }) {
  const { ed } = useSubtitles();
  const { fail } = useToast();
  const assets = useQuery({ queryKey: ['assets', 'picker', 'font'], queryFn: () => hub.assets({ kind: 'font' }), enabled: isOpen });
  const [busy, setBusy] = useState<string | null>(null);

  const use = async (source: MediaSource, key: string) => {
    setBusy(key);
    try {
      const path = await ed.resolve(source);
      onPick(source, await transcribe.fontFamily(path, ed.trust));
    } catch (err) {
      fail('Schrift konnte nicht verwendet werden', err);
    } finally {
      setBusy(null);
    }
  };

  const pickLocal = async () => {
    const path = await open({ multiple: false, directory: false, filters: [{ name: 'Schrift', extensions: FONT_EXT }] });
    if (typeof path !== 'string') return;
    try {
      await engineSettings.allowFile(path);
    } catch (err) {
      return fail('Datei konnte nicht freigegeben werden', err);
    }
    await use({ kind: 'path', path }, path);
  };

  return (
    <Dialog
      open={isOpen}
      onOpenChange={onOpenChange}
      title="Schrift wählen"
      description="Schriften aus der Bibliothek des Teams oder eine Datei (.ttf, .otf) von diesem Computer."
      footer={
        <Button onClick={() => void pickLocal()}>
          <FolderOpen />
          Von diesem Computer…
        </Button>
      }
    >
      {assets.isPending ? (
        <LoadingState />
      ) : assets.isError ? (
        <ErrorState error={assets.error} onRetry={() => void assets.refetch()} title="Bibliothek konnte nicht geladen werden" />
      ) : !assets.data.length ? (
        <Hint>In der Bibliothek liegen noch keine Schriften.</Hint>
      ) : (
        <ul className="flex max-h-[320px] flex-col overflow-y-auto">
          {assets.data.map((a) => (
            <li key={a.id}>
              <button
                type="button"
                className="flex w-full cursor-pointer items-center gap-2 rounded-sm border-0 bg-transparent px-2 py-1.5 text-left text-sm text-text hover:bg-surface-raised"
                disabled={!!busy}
                onClick={() => {
                  const source: MediaSource = { kind: 'asset', id: a.id };
                  rememberName(source, assetFileName(a));
                  void use(source, a.id);
                }}
              >
                <Type className="size-4 text-muted" aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate">{a.name}</span>
                {busy === a.id && <span className="text-micro text-muted">wird geladen…</span>}
              </button>
            </li>
          ))}
        </ul>
      )}
      {busy && !assets.data?.some((a) => a.id === busy) && <Hint>{fileName(busy)} wird gelesen…</Hint>}
    </Dialog>
  );
}
