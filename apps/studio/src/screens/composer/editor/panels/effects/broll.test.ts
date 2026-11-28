import { describe, expect, it } from 'vitest';
import { extractKeywords, folderPaths, matchAssets, nameTokens, segmentsFromCues, similarity, stem } from './broll';

const asset = (id: string, name: string, kind = 'video', tags: string[] = [], folder_id: string | null = null) => ({ id, name, kind, tags, folder_id });

describe('segmentsFromCues', () => {
  it('groups cues and splits at pauses and length', () => {
    const cue = (s: number, e: number, text: string) => ({ start_ms: s, end_ms: e, text });
    const seg = segmentsFromCues([cue(0, 2000, 'Hallo'), cue(2100, 4000, 'und'), cue(4100, 6000, 'weiter'), cue(9000, 10_000, 'Neu')]);
    expect(seg.map((s) => [s.start_ms, s.end_ms, s.text])).toEqual([
      [0, 6000, 'Hallo und weiter'],
      [9000, 10_000, 'Neu'],
    ]);
    expect(seg.map((s) => s.index)).toEqual([0, 1]);
  });
});

describe('extractKeywords', () => {
  it('keeps nouns and drops stop words', () => {
    const kw = extractKeywords('Heute zeige ich euch, wie man in den Bergen einen perfekten Kaffee kocht. Der Kaffee schmeckt am See besonders gut.');
    expect(kw[0]).toBe('Kaffee');
    expect(kw).toContain('Bergen');
    expect(kw).not.toContain('heute');
    expect(kw).not.toContain('ich');
    expect(kw.length).toBeLessThanOrEqual(4);
  });
});

describe('matching', () => {
  it('stems and compares fuzzily', () => {
    expect(stem('Bergen')).toBe(stem('Berg'));
    expect(stem('Kaffees')).toBe(stem('Kaffee'));
    expect(similarity('kaffee', 'kafee')).toBeGreaterThan(0.8);
  });

  it('splits asset names', () => {
    expect(nameTokens('drone_city-night2.mp4')).toEqual(['drone', 'city', 'night2']);
    expect(nameTokens('KaffeeTasse.JPG')).toEqual(['kaffee', 'tasse']);
  });

  it('ranks tags, names and folders', () => {
    const folders = folderPaths([
      { id: 'f1', parent_id: null, name: 'Natur' },
      { id: 'f2', parent_id: 'f1', name: 'Gebirge' },
    ]);
    const assets = [
      asset('a', 'IMG_0001.jpg', 'image', ['Berg', 'Sonnenaufgang']),
      asset('b', 'kaffeetasse-closeup.mp4'),
      asset('c', 'random.mp4', 'video', [], 'f2'),
      asset('d', 'berge.mp3', 'audio'),
      asset('e', 'stadt.mp4'),
    ];
    const berg = matchAssets(['Berge'], assets, folders);
    expect(berg[0]!.asset.id).toBe('a');
    expect(berg.map((m) => m.asset.id)).not.toContain('d'); // audio is no B-roll
    expect(matchAssets(['Kaffee'], assets, folders)[0]!.asset.id).toBe('b');
    expect(matchAssets(['Gebirge'], assets, folders)[0]!.asset.id).toBe('c');
    expect(matchAssets(['Flugzeug'], assets, folders)).toEqual([]);
  });

  it('scores partial keyword sets lower', () => {
    const assets = [asset('a', 'berg-see.mp4'), asset('b', 'berg.mp4')];
    const m = matchAssets(['Berg', 'See'], assets);
    expect(m[0]!.asset.id).toBe('a');
    expect(m[0]!.score).toBeGreaterThan(m[1]!.score);
  });
});
