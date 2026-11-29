import { Button } from '@fanout/ui/components/button';
import { Progress } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { useToast } from '@fanout/ui/components/toast';
import { save } from '@tauri-apps/plugin-dialog';
import { Download, X } from 'lucide-react';
import { useRef, useState } from 'react';
import { ChannelLabel } from '../../../../components/ui';
import { isCanceled, PRESET_LABEL, render, type Job, type Preset, type RenderResult } from '../../../../lib/engine';
import { timelineMs } from '../../../../lib/project';
import { useEditor } from '../EditorContext';
import { presetFor } from '../publish';
import { resolveProject } from '../resolve';
import { projectForPreset, subtitlesAssFor } from '../subtitles';
import { Hint, PanelSection } from './common';

const EXPORT_PRESETS: Preset[] = ['master', 'youtube', 'shorts', 'tiktok', 'reels'];

export function OutputPanel() {
  const { project, post, trust } = useEditor();
  const { toast, fail } = useToast();
  const [preset, setPreset] = useState<Preset>('master');
  const [progress, setProgress] = useState<number | null>(null);
  const job = useRef<Job<RenderResult> | null>(null);
  const total = timelineMs(project);

  const exportFile = async () => {
    const path = await save({ defaultPath: `${post.title || 'video'}-${preset}.mp4`, filters: [{ name: 'Video', extensions: ['mp4'] }] });
    if (!path) return;
    setProgress(0);
    try {
      const resolved = projectForPreset(await resolveProject(project, trust), [preset]);
      const ass = await subtitlesAssFor(resolved, undefined, trust);
      job.current = render.run(resolved, preset, trust, { subtitlesAss: ass, output: path }, (p) => setProgress(p.fraction));
      const out = await job.current.promise;
      toast({ tone: 'success', title: 'Video gespeichert', description: out.warnings.join(' ') || undefined });
    } catch (err) {
      if (!isCanceled(err)) fail('Export fehlgeschlagen', err);
    } finally {
      job.current = null;
      setProgress(null);
    }
  };

  return (
    <>
      <PanelSection title="Beim Veröffentlichen">
        <Hint>Fanout erstellt für jede Plattform automatisch eine passende Datei und lädt sie hoch.</Hint>
        {post.targets.length === 0 ? (
          <Hint>Noch keine Kanäle ausgewählt.</Hint>
        ) : (
          post.targets.map((t) => (
            <div key={t.id} className="flex items-center gap-2 text-xs">
              <ChannelLabel channel={t.channel} className="min-w-0 flex-1" />
              <span className="text-muted">{PRESET_LABEL[presetFor(t.channel.platform, project.canvas, total)]}</span>
            </div>
          ))
        )}
      </PanelSection>
      <PanelSection title="Als Datei speichern">
        <Select value={preset} onChange={setPreset} options={EXPORT_PRESETS.map((p) => ({ value: p, label: PRESET_LABEL[p] }))} aria-label="Format" />
        {progress !== null ? (
          <div className="flex items-center gap-2">
            <Progress value={progress * 100} className="flex-1" label="Export" />
            <span className="font-mono text-xs text-muted">{Math.round(progress * 100)} %</span>
            <Button size="icon-sm" variant="ghost" aria-label="Export abbrechen" onClick={() => job.current?.cancel()}>
              <X />
            </Button>
          </div>
        ) : (
          <Button size="sm" onClick={() => void exportFile()} className="self-start" disabled={total <= 0}>
            <Download />
            Speichern unter…
          </Button>
        )}
      </PanelSection>
    </>
  );
}
