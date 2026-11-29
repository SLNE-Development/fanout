/**
 * YouTube caption track from the editor's subtitles: at publish time the cues are exported as SRT, uploaded
 * once (remembered by file) and attached to every YouTube target (`options.captions`). A caption file the
 * user added by hand for the same language wins; an earlier automatic track is replaced.
 */
import { useCallback } from 'react';
import { transcribe, type Trust } from '../../../../../lib/engine';
import type { Media, Platform, TargetInput, YouTubeOptions } from '../../../../../lib/hub';
import { LANGUAGES } from '../../../../../lib/constants';
import type { Project } from '../../../../../lib/project';
import { useUploads } from '../../../../../lib/uploads';
import { cuesToTranscript } from '../../subtitles';
import { toAssStyle } from './style';

const UPLOADED_KEY = 'fanout.captionUploads';

type Uploaded = Record<string, { media_id: string; at: number }>;

function readUploaded(): Uploaded {
  try {
    return JSON.parse(localStorage.getItem(UPLOADED_KEY) ?? '{}') as Uploaded;
  } catch {
    return {};
  }
}

function rememberUpload(path: string, mediaId: string) {
  const map = readUploaded();
  map[path] = { media_id: mediaId, at: Date.now() };
  const entries = Object.entries(map)
    .sort((a, b) => b[1].at - a[1].at)
    .slice(0, 100);
  try {
    localStorage.setItem(UPLOADED_KEY, JSON.stringify(Object.fromEntries(entries)));
  } catch {
    // ignore
  }
}

/** Media ids of caption tracks Fanout attached automatically (they may be replaced). */
const autoIds = () => new Set(Object.values(readUploaded()).map((v) => v.media_id));

export function wantsYoutubeCaptions(p: Project | null | undefined): boolean {
  return !!p?.subtitles?.cues?.length && p.subtitles.youtube_captions !== false;
}

export const captionName = (language: string) => `${LANGUAGES.find((l) => l.code === language)?.label ?? language} (Fanout)`;

/**
 * Adds the caption track to the YouTube targets of a post input. Returns the new targets, or null when
 * nothing changes (no subtitles, no YouTube target, switched off).
 */
export function withCaptionTrack(
  inputs: TargetInput[],
  platformOf: (channelId: string) => Platform | undefined,
  mediaId: string,
  language: string,
  auto: Set<string> = autoIds(),
): TargetInput[] | null {
  const ownIds = new Set([...auto, mediaId]);
  let changed = false;
  const next = inputs.map((t) => {
    if (platformOf(t.channel_id) !== 'youtube') return t;
    const options = t.options as YouTubeOptions;
    const before = options.captions ?? [];
    // Earlier automatic tracks go; files the user added stay, and one for this language wins over ours.
    const handMade = before.filter((c) => !ownIds.has(c.media_id));
    const captions = handMade.some((c) => c.language === language) ? handMade : [...handMade, { media_id: mediaId, language, name: captionName(language) }];
    if (JSON.stringify(captions) === JSON.stringify(before)) return t;
    changed = true;
    return { ...t, options: { ...options, captions } };
  });
  return changed ? next : null;
}

/** Publish-time hook: uploads the SRT once and attaches it to the YouTube targets. */
export function useYoutubeCaptions() {
  const uploads = useUploads();
  return useCallback(
    async ({ project, trust, inputs, platformOf }: { project: Project | null; trust: Trust; inputs: TargetInput[]; platformOf: (channelId: string) => Platform | undefined }) => {
      if (!project || !wantsYoutubeCaptions(project) || !inputs.some((t) => platformOf(t.channel_id) === 'youtube')) return null;
      const subs = project.subtitles!;
      const language = subs.language && subs.language !== 'auto' ? subs.language : 'de';
      const style = toAssStyle(subs.style, project.canvas.width, project.canvas.height);
      const path = await transcribe.exportFile(cuesToTranscript(subs.cues ?? [], language), 'srt', { style }, trust);
      let mediaId = readUploaded()[path]?.media_id ?? null;
      if (!mediaId) {
        const media = await uploads.start<Media>({ kind: 'media', path, query: { filename: `untertitel-${language}.srt` }, note: 'Untertitel für YouTube' });
        mediaId = media.id;
        rememberUpload(path, mediaId);
      }
      return withCaptionTrack(inputs, platformOf, mediaId, language);
    },
    [uploads],
  );
}
