/**
 * The feature packages' steps in "Aus Clips erstellen" (imported once by the screen):
 *
 * - **Auto-Reframe** (effects, E3): clips whose aspect differs from the canvas get a crop path that follows
 *   faces or motion; without tracking they keep the renderer's centre fit.
 * - **Untertitel** (subtitles, E2): when someone speaks and the speech model is on this computer, the words become
 *   subtitles in the channel's style (else the shipped look), burned in for TikTok/Reels/Shorts.
 */
import { hub } from '../../lib/hub';
import { reframeProject } from '../composer/editor/panels/effects/reframe';
import { autoSubtitles, SubtitlesUnavailable } from '../composer/editor/panels/subtitles/auto';
import { DIRECTION, registerMakeVideoExtra, SkipExtra } from './pipeline';

registerMakeVideoExtra({
  id: 'reframe',
  label: 'Auto-Reframe',
  run: async (project, { trust, analysisFor, onProgress }) => {
    const target = project.canvas.width / project.canvas.height;
    const indices = (project.video ?? []).flatMap((c, i) => {
      const v = analysisFor(c.source)?.info.video;
      if (!v) return [];
      const w = v.display_width || v.width;
      const h = v.display_height || v.height;
      return w && h && Math.abs(w / h - target) > 0.01 ? [i] : [];
    });
    if (!indices.length) return project;
    const run = await reframeProject(project, {
      trust,
      size: null,
      indices,
      scenesFor: (source) => (analysisFor(source)?.scenes ?? []).map((s) => s.at_ms),
      onProgress,
    });
    return run.project;
  },
});

registerMakeVideoExtra({
  id: 'subtitles',
  label: 'Untertitel',
  run: async (project, { input, trust, speech, onProgress }) => {
    if (input.subtitles === false) throw new SkipExtra('nicht gewählt');
    if (!speech) return project;
    const platform = DIRECTION[input.direction].platform;
    const channelIds = await hub
      .channels()
      .then((list) => list.filter((c) => c.platform === platform).map((c) => c.id))
      .catch(() => [] as string[]);
    try {
      const vertical = project.canvas.height > project.canvas.width;
      const { project: next } = await autoSubtitles(project, { trust, channelIds, burnIn: vertical, onProgress: (p) => onProgress((p.done + p.fraction) / Math.max(1, p.total)) });
      return next;
    } catch (err) {
      if (err instanceof SubtitlesUnavailable) throw new SkipExtra('Sprachmodell noch nicht geladen, siehe Einstellungen');
      throw err;
    }
  },
});
