/**
 * Where the subtitles go: burned into the video per platform, as a YouTube caption track, or saved as a file.
 */
import { Button } from '@fanout/ui/components/button';
import { Select } from '@fanout/ui/components/select';
import { Switch } from '@fanout/ui/components/switch';
import { useToast } from '@fanout/ui/components/toast';
import { save } from '@tauri-apps/plugin-dialog';
import { FileDown } from 'lucide-react';
import { LANGUAGES } from '../../../../../lib/constants';
import { PRESET_LABEL, transcribe, type Preset, type SubtitleFormat } from '../../../../../lib/engine';
import { timelineMs } from '../../../../../lib/project';
import { presetFor } from '../../publish';
import { burnInFor, cuesToTranscript } from '../../subtitles';
import { Hint, PanelSection } from '../common';
import { toAssStyle } from './style';
import { useSubtitles } from './useSubtitles';

const PLATFORM_PRESETS: Preset[] = ['tiktok', 'reels', 'shorts', 'youtube'];

export function OutputSection() {
  const { ed, subs, cues, patch } = useSubtitles();
  const { readOnly, project, post } = ed;
  const { toast, fail } = useToast();
  if (!subs || !cues.length) return null;

  const used = new Set(post.targets.map((t) => presetFor(t.channel.platform, project.canvas, timelineMs(project))));
  const hasYoutube = post.targets.some((t) => t.channel.platform === 'youtube');
  const language = subs.language && subs.language !== 'auto' ? subs.language : 'de';

  const setBurn = (preset: Preset, value: boolean) => patch({ burn_in_presets: { ...(subs.burn_in_presets ?? {}), [preset]: value } });

  const exportAs = async (format: SubtitleFormat) => {
    const path = await save({ defaultPath: `${post.title || 'untertitel'}.${language}.${format}`, filters: [{ name: 'Untertitel', extensions: [format] }] });
    if (!path) return;
    try {
      const text = await transcribe.export(cuesToTranscript(cues, language), format, { style: toAssStyle(subs.style, project.canvas.width, project.canvas.height) });
      await transcribe.writeTextFile(path, text);
      toast({ tone: 'success', title: 'Untertitel gespeichert' });
    } catch (err) {
      fail('Untertitel konnten nicht gespeichert werden', err);
    }
  };

  return (
    <PanelSection title="Ausgabe">
      <Hint>Ins Video eingebrannt sind Untertitel überall sichtbar – auch ohne Ton. YouTube zeigt sie lieber als eigene Spur.</Hint>
      <div className="flex flex-col gap-1.5">
        {PLATFORM_PRESETS.map((p) => (
          <label key={p} className="flex items-center gap-2 text-xs">
            <Switch checked={burnInFor(subs, p)} onCheckedChange={(v) => setBurn(p, v)} disabled={readOnly} />
            <span className="flex-1">Einbrennen für {PRESET_LABEL[p]}</span>
            {used.has(p) && <span className="text-micro text-muted">in diesem Post</span>}
          </label>
        ))}
        <label className="flex items-center gap-2 text-xs">
          <Switch checked={!!subs.burn_in} onCheckedChange={(v) => patch({ burn_in: v })} disabled={readOnly} />
          <span className="flex-1" title="Gilt für „Vorschau rendern“ und „Als Datei speichern“ (Bestes Original)">
            In Vorschau und Datei-Export zeigen
          </span>
        </label>
      </div>
      <label className="flex items-center gap-2 text-xs">
        <Switch checked={subs.youtube_captions !== false} onCheckedChange={(v) => patch({ youtube_captions: v })} disabled={readOnly} />
        <span className="flex-1">Bei YouTube als Untertitelspur hochladen</span>
        {hasYoutube && <span className="text-micro text-muted">in diesem Post</span>}
      </label>
      <div className="flex items-center gap-2 text-xs">
        <span className="text-muted">Sprache</span>
        <Select
          aria-label="Sprache der Untertitel"
          className="w-40"
          value={language}
          onChange={(v) => patch({ language: v })}
          disabled={readOnly}
          options={[...(LANGUAGES.some((l) => l.code === language) ? [] : [{ value: language, label: language }]), ...LANGUAGES.map((l) => ({ value: l.code, label: l.label }))]}
        />
      </div>
      <div className="flex gap-1.5">
        <Button size="sm" onClick={() => void exportAs('srt')} title="SubRip – für die meisten Programme und Plattformen">
          <FileDown />
          SRT speichern
        </Button>
        <Button size="sm" onClick={() => void exportAs('vtt')} title="WebVTT – für Webseiten-Player">
          <FileDown />
          VTT speichern
        </Button>
      </div>
    </PanelSection>
  );
}
