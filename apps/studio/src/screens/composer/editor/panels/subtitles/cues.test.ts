import { describe, expect, it } from 'vitest';
import type { Cue } from '../../../../../lib/project';
import { burnInFor, projectForPreset } from '../../subtitles';
import { withCaptionTrack } from './captions';
import {
  activeWord,
  buildCues,
  capitalizeSentences,
  displayAt,
  layoutCues,
  mergeWithNext,
  regroupCues,
  replaceInCues,
  retimeCue,
  retimeWord,
  setCueText,
  shiftCues,
  splitCue,
  tidySpacing,
} from './cues';
import { cutMarkers } from './suggestions';
import { joinColor, scaledPreset, splitColor, toAssStyle, BUILTIN_PRESETS } from './style';

const w = (text: string, start: number, end: number, group = 'g') => ({ text, start_ms: start, end_ms: end, group });

describe('building cues', () => {
  it('groups words by segment, line limits and pauses (like build_cues)', () => {
    const words = [w('Hallo', 0, 300), w('zusammen,', 300, 700), w('heute', 800, 1100), w('zeige', 1100, 1400), w('ich', 1400, 1500), w('Neu', 3000, 3400), w('Satz', 3400, 3800, 'h')];
    const cues = buildCues(words, { maxChars: 16, maxLines: 1 });
    expect(cues.map((c) => c.text)).toEqual(['Hallo zusammen,', 'heute zeige ich', 'Neu', 'Satz']);
    expect(cues[0]).toMatchObject({ start_ms: 0, end_ms: 700 });
    // Pause > 1.2 s starts a new cue even with room left.
    expect(buildCues(words.slice(3, 6), { maxChars: 40, maxLines: 2 }).map((c) => c.text)).toEqual(['zeige ich', 'Neu']);
  });

  it('keeps a minimum display time without overlapping the next cue', () => {
    const cues = buildCues([w('Ja', 0, 50, 'a'), w('Nein', 200, 400, 'b'), w('Gut', 1000, 1050, 'c')], { maxChars: 20, maxLines: 2 });
    expect(cues.map((c) => [c.start_ms, c.end_ms])).toEqual([
      [0, 200],
      [200, 500],
      [1000, 1300],
    ]);
  });

  it('lays out long cues into several on-screen cues and finds the highlighted word', () => {
    const cue: Cue = { start_ms: 0, end_ms: 3000, text: 'eins zwei drei vier', words: [w('eins', 0, 500), w('zwei', 600, 1000), w('drei', 1500, 2000), w('vier', 2100, 3000)] };
    const layout = layoutCues([cue], { maxChars: 9, maxLines: 1 });
    expect(layout.map((d) => d.lines.map((l) => l.map((x) => x.text).join(' ')))).toEqual([['eins zwei'], ['drei vier']]);
    expect(displayAt(layout, 800)).toBe(layout[0]);
    expect(displayAt(layout, 1200)).toBeNull(); // gap between the two on-screen cues
    expect(displayAt(layout, 2500)).toBe(layout[1]);
    expect(activeWord(layout[0]!, 100)).toEqual({ index: 0, since: 100 });
    expect(activeWord(layout[0]!, 700)).toEqual({ index: 1, since: 100 });
  });
});

describe('editing cues', () => {
  const cues: Cue[] = [
    { start_ms: 0, end_ms: 1000, text: 'hallo welt.', words: [w('hallo', 0, 400), w('welt.', 500, 1000)] },
    { start_ms: 1200, end_ms: 2000, text: 'wie geht ,es', words: [w('wie', 1200, 1400), w('geht', 1400, 1600), w(',es', 1700, 2000)] },
  ];

  it('changes text, keeping word timings when the word count stays', () => {
    expect(setCueText(cues[0]!, 'Hallo Welt!').words!.map((x) => [x.text, x.start_ms])).toEqual([
      ['Hallo', 0],
      ['Welt!', 500],
    ]);
    const spread = setCueText(cues[0]!, 'Hallo schöne Welt');
    expect(spread.words!.length).toBe(3);
    expect(spread.words![0]!.start_ms).toBe(0);
    expect(spread.words![2]!.end_ms).toBe(1000);
  });

  it('merges, splits, shifts and retimes', () => {
    const merged = mergeWithNext(cues, 0);
    expect(merged).toHaveLength(1);
    expect(merged[0]).toMatchObject({ start_ms: 0, end_ms: 2000, text: 'hallo welt. wie geht ,es' });
    const split = splitCue(merged, 0, 2);
    expect(split.map((c) => [c.text, c.start_ms, c.end_ms])).toEqual([
      ['hallo welt.', 0, 1000],
      ['wie geht ,es', 1200, 2000],
    ]);
    expect(shiftCues(cues, -500)[0]!.start_ms).toBe(0);
    expect(shiftCues(cues, 250, new Set([1]))[1]!.words![0]!.start_ms).toBe(1450);
    // Edges stay between the neighbours; words scale into the new range.
    const re = retimeCue(cues, 0, -100, 1500);
    expect([re[0]!.start_ms, re[0]!.end_ms]).toEqual([0, 1200]);
    expect(re[0]!.words![1]!.start_ms).toBe(600);
    const word = retimeWord(cues[0]!, 1, 300, 2000);
    expect([word.words![1]!.start_ms, word.words![1]!.end_ms]).toEqual([400, 1000]);
  });

  it('searches and replaces, capitalises sentences, tidies spacing', () => {
    const { cues: replaced, count } = replaceInCues(cues, 'WELT', 'Erde');
    expect(count).toBe(1);
    expect(replaced[0]!.text).toBe('hallo Erde.');
    expect(replaceInCues(cues, 'ge', 'x', { wholeWord: true }).count).toBe(0);
    expect(capitalizeSentences(cues).map((c) => c.text)).toEqual(['Hallo welt.', 'Wie geht ,es']);
    expect(tidySpacing([{ start_ms: 0, end_ms: 1, text: 'Hallo , du', words: [w('Hallo', 0, 1), w(',', 1, 1), w('du', 1, 1)] }])[0]!.text).toBe('Hallo, du');
  });

  it('regroups by new limits without gluing sentences together', () => {
    const regrouped = regroupCues(cues, { maxChars: 40, maxLines: 2 });
    expect(regrouped.map((c) => c.text)).toEqual(['hallo welt.', 'wie geht ,es']);
  });
});

describe('styles and output', () => {
  it('maps the project style onto the ASS writer and scales presets', () => {
    const preset = BUILTIN_PRESETS.find((p) => p.id === 'builtin:bold-yellow')!;
    const vertical = scaledPreset(preset, { width: 1080, height: 1920 });
    expect(vertical.font_size).toBe(96);
    const landscape = scaledPreset(preset, { width: 1920, height: 1080 });
    expect(landscape.position).toBe('bottom');
    expect(landscape.max_chars_per_line).toBeGreaterThan(vertical.max_chars_per_line!);
    const ass = toAssStyle(vertical, 1080, 1920);
    expect(ass).toMatchObject({ karaoke: 'word_highlight', margin: 576, margin_h: 60, uppercase: true });
    expect(toAssStyle({ karaoke: true }, 1080, 1920).karaoke).toBe('word_highlight');
    expect(splitColor('#11223380')).toEqual({ hex: '#112233', alpha: 128 / 255 });
    expect(joinColor('#112233', 0.5)).toBe('#11223380');
    expect(joinColor('#112233', 1)).toBe('#112233');
  });

  it('burns in per platform (not for YouTube long-form by default)', () => {
    const subs = { burn_in: true, cues: [{ start_ms: 0, end_ms: 1, text: 'x' }] };
    expect(burnInFor(subs, 'tiktok')).toBe(true);
    expect(burnInFor(subs, 'youtube')).toBe(false);
    expect(burnInFor({ ...subs, burn_in_presets: { youtube: true, reels: false } }, 'youtube')).toBe(true);
    expect(burnInFor({ ...subs, burn_in_presets: { reels: false } }, 'reels')).toBe(false);
    expect(burnInFor({ burn_in: true, cues: [] }, 'tiktok')).toBe(false);
    const p = { version: 1, canvas: { width: 1080, height: 1920, fps: 30 }, subtitles: subs };
    expect(projectForPreset(p, ['youtube']).subtitles!.burn_in).toBe(false);
    expect(projectForPreset(p, ['shorts'])).toBe(p);
    // One file for YouTube and TikTok: TikTok wants them burned in.
    expect(projectForPreset(p, ['youtube', 'tiktok']).subtitles!.burn_in).toBe(true);
  });

  it('attaches the caption track to YouTube targets only, replacing older automatic tracks', () => {
    const inputs = [
      { channel_id: 'yt', options: { captions: [{ media_id: 'old-auto', language: 'de', name: 'Deutsch (Fanout)' }, { media_id: 'mine', language: 'en', name: 'Englisch' }] } },
      { channel_id: 'tt', options: { privacy_level: 'PUBLIC' } },
    ] as never;
    const platformOf = (id: string) => (id === 'yt' ? 'youtube' : 'tiktok') as never;
    const next = withCaptionTrack(inputs, platformOf, 'new', 'de', new Set(['old-auto']))!;
    expect((next[0]!.options as { captions: unknown[] }).captions).toEqual([
      { media_id: 'mine', language: 'en', name: 'Englisch' },
      { media_id: 'new', language: 'de', name: 'Deutsch (Fanout)' },
    ]);
    expect(next[1]).toBe((inputs as unknown[])[1]);
    // Unchanged second time; a hand-made file for the language wins.
    expect(withCaptionTrack(next, platformOf, 'new', 'de', new Set(['old-auto', 'new']))).toBeNull();
    expect(withCaptionTrack(next, platformOf, 'new', 'en', new Set(['old-auto', 'new']))![0]!.options).toEqual({ captions: [{ media_id: 'mine', language: 'en', name: 'Englisch' }] });
  });

  it('turns transcript cuts and silences into markers without duplicates', () => {
    const markers = cutMarkers(
      [
        { start_ms: 1000, end_ms: 1300, kind: { kind: 'filler', word: 'ähm', confidence: 'high' } },
        { start_ms: 3150, end_ms: 4850, kind: { kind: 'pause', gap_ms: 2000 } },
      ],
      [
        { start_ms: 3000, end_ms: 5000 }, // same pause from the analysis → dropped
        { start_ms: 8000, end_ms: 9000 },
        { start_ms: 10_000, end_ms: 10_400 }, // shorter than the threshold
      ],
      700,
    );
    expect(markers.map((m) => [m.kind, m.at_ms, m.duration_ms, m.label])).toEqual([
      ['filler', 1000, 300, 'ähm'],
      ['silence', 3150, 1700, 'Pause'],
      ['silence', 8150, 700, 'Stille'],
    ]);
  });
});
