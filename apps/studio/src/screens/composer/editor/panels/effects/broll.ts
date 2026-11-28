/**
 * B-roll suggestions (pure): transcript → segments → keywords → matching assets from the library.
 *
 * Keywords come from the local AI (`broll_keywords`) when it runs; otherwise `extractKeywords` picks nouns
 * with a simple heuristic (stop words removed, capitalised German words and longer words preferred). Matching
 * scores keyword overlap with an asset's name, tags and folder names, with light stemming and a fuzzy match
 * for typos and compounds.
 */
import type { Cue } from '../../../../../lib/project';

export type Segment = { index: number; start_ms: number; end_ms: number; text: string };

/** Groups cues (timeline time) into segments of about `targetMs`, splitting at pauses. */
export function segmentsFromCues(cues: Cue[] | undefined, opts: { targetMs?: number; maxMs?: number; pauseMs?: number } = {}): Segment[] {
  const target = opts.targetMs ?? 5000;
  const max = opts.maxMs ?? 9000;
  const pause = opts.pauseMs ?? 1200;
  const out: Segment[] = [];
  let cur: Omit<Segment, 'index'> | null = null;
  for (const c of [...(cues ?? [])].sort((a, b) => a.start_ms - b.start_ms)) {
    const text = c.text.trim();
    if (!text || c.end_ms <= c.start_ms) continue;
    if (cur && (c.start_ms - cur.end_ms > pause || c.end_ms - cur.start_ms > max || cur.end_ms - cur.start_ms >= target)) {
      out.push({ index: out.length, ...cur });
      cur = null;
    }
    cur = cur ? { start_ms: cur.start_ms, end_ms: c.end_ms, text: `${cur.text} ${text}` } : { start_ms: c.start_ms, end_ms: c.end_ms, text };
  }
  if (cur) out.push({ index: out.length, ...cur });
  return out;
}

const STOPWORDS = new Set(
  (
    'aber alle allem allen aller alles also als am an andere anderen auch auf aus bei beim bin bis bist bitte da dabei dadurch dafür dagegen daher damit dann ' +
    'daran darauf darum das dass davon dazu dein deine dem den denn der des deshalb dich die dies diese diesem diesen dieser dieses dir doch dort du durch eben ' +
    'ein eine einem einen einer eines einfach einmal er es etwa etwas euch euer eure für gab ganz gar gibt gleich genau gerade gewesen habe haben hast hat hatte ' +
    'hatten hier hin hinter ich ihm ihn ihnen ihr ihre im immer in ins ist ja jede jedem jeden jeder jedes jetzt kann kannst kein keine keinen klar kommt können ' +
    'könnt könnte machen macht mal man manchmal mehr mein meine mich mir mit muss müssen nach nicht nichts noch nun nur ob oder ohne okay sehr sein seine selbst ' +
    'sich sie sind so solche soll sollen sollte sondern sonst schon über um und uns unser unsere unter viel viele vom von vor wann war waren warum was weil weiter ' +
    'welche welcher wenn wer werde werden wie wieder will wir wird wirklich wo wohl wollen würde würden zu zum zur zwar zwischen heute morgen gestern leute ding dinge ' +
    'sache sachen mal halt eigentlich quasi irgendwie natürlich vielleicht schon also hallo tschüss danke video videos kanal ' +
    'the a an and or but if then than that this these those to of in on at for with from by is are was were be been being it its you your we our they their ' +
    'he she him her his i me my so just like really very can could would should will do does did have has had not no yes okay what which who how when where why'
  ).split(/\s+/),
);

const tokenize = (text: string) => text.match(/[\p{L}\p{N}]+/gu) ?? [];

/**
 * Up to `max` keywords of a text without AI: content words that are not stop words, ranked by how often they
 * occur, whether they look like German nouns (capitalised inside a sentence) and their length.
 */
export function extractKeywords(text: string, max = 4): string[] {
  const scores = new Map<string, { word: string; score: number }>();
  const sentences = text.split(/(?<=[.!?])\s+/);
  for (const sentence of sentences) {
    tokenize(sentence).forEach((word, i) => {
      const lower = word.toLowerCase();
      if (lower.length < 3 || STOPWORDS.has(lower) || /^\d+$/.test(lower)) return;
      const noun = i > 0 && /^\p{Lu}/u.test(word);
      const score = 1 + (noun ? 1.5 : 0) + Math.min(1, (lower.length - 3) / 8);
      const e = scores.get(lower);
      if (e) e.score += score;
      else scores.set(lower, { word: noun ? word : lower, score });
    });
  }
  return [...scores.values()]
    .sort((a, b) => b.score - a.score)
    .slice(0, max)
    .map((e) => e.word);
}

/** Very light stemming for German and English plural/inflection endings. */
export function stem(word: string): string {
  let w = word.toLowerCase().replace(/ä/g, 'a').replace(/ö/g, 'o').replace(/ü/g, 'u').replace(/ß/g, 'ss');
  // Up to two endings ("Kaffees" → "kaffe" → "kaff", "Bergen" → "berg").
  for (let round = 0; round < 2; round++) {
    const suffix = ['ungen', 'ung', 'chen', 'ern', 'en', 'er', 'es', 'e', 'n', 's'].find((s) => w.length - s.length >= 4 && w.endsWith(s));
    if (!suffix) break;
    w = w.slice(0, -suffix.length);
  }
  return w;
}

/** Levenshtein similarity 0..1. */
export function similarity(a: string, b: string): number {
  if (a === b) return 1;
  if (!a.length || !b.length) return 0;
  let prev = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const cur = [i];
    for (let j = 1; j <= b.length; j++) cur[j] = Math.min(prev[j]! + 1, cur[j - 1]! + 1, prev[j - 1]! + (a[i - 1] === b[j - 1] ? 0 : 1));
    prev = cur;
  }
  return 1 - prev[b.length]! / Math.max(a.length, b.length);
}

/** Words of an asset name such as `drone_city-night2.mp4` or `KaffeeTasse.jpg`. */
export function nameTokens(name: string): string[] {
  const base = name.replace(/\.[a-z0-9]{2,4}$/i, '');
  return tokenize(base.replace(/([a-zäöü])([A-ZÄÖÜ])/g, '$1 $2'))
    .map((t) => t.toLowerCase())
    .filter((t) => t.length >= 2 && !/^\d+$/.test(t));
}

export type AssetLike = { id: string; name: string; tags: string[]; kind: string; folder_id: string | null };
export type AssetMatch<A extends AssetLike = AssetLike> = { asset: A; score: number; matched: string[] };

/** How well one keyword matches one asset word (0..1). */
function wordScore(keyword: string, word: string): number {
  if (keyword === word) return 1;
  const ks = stem(keyword);
  const ws = stem(word);
  if (ks === ws) return 0.9;
  // Compounds: "Kaffeetasse" contains "kaffee", "Bergsee" contains "see" (only for longer parts).
  if (ks.length >= 4 && ws.includes(ks)) return 0.75;
  if (ws.length >= 4 && ks.includes(ws)) return 0.7;
  const sim = similarity(ks, ws);
  return sim >= 0.8 ? 0.6 * sim : 0;
}

/**
 * Ranks image/video assets for a set of keywords. Tags count fully, name words slightly less, folder names
 * least. The score is the average best match per keyword (0..1); assets below `minScore` are dropped.
 */
export function matchAssets<A extends AssetLike>(
  keywords: string[],
  assets: A[],
  folderNames: Map<string, string[]> = new Map(),
  opts: { limit?: number; minScore?: number } = {},
): AssetMatch<A>[] {
  const kws = [...new Set(keywords.map((k) => k.toLowerCase().trim()).filter(Boolean))].flatMap((k) => (k.includes(' ') ? [k, ...k.split(/\s+/)] : [k]));
  if (kws.length === 0) return [];
  const out: AssetMatch<A>[] = [];
  for (const asset of assets) {
    if (asset.kind !== 'image' && asset.kind !== 'video') continue;
    const fields: [string[], number][] = [
      [asset.tags.flatMap((t) => [t.toLowerCase(), ...nameTokens(t)]), 1],
      [nameTokens(asset.name), 0.9],
      [(asset.folder_id ? (folderNames.get(asset.folder_id) ?? []) : []).flatMap(nameTokens), 0.6],
    ];
    let total = 0;
    const matched: string[] = [];
    for (const k of kws) {
      let best = 0;
      for (const [words, weight] of fields) for (const w of words) best = Math.max(best, wordScore(k, w) * weight);
      if (best > 0) matched.push(k);
      total += best;
    }
    // Multi-word keywords add their parts; normalise by the number of distinct original keywords.
    const score = Math.min(1, total / Math.max(1, keywords.length));
    if (score >= (opts.minScore ?? 0.2)) out.push({ asset, score: Math.round(score * 100) / 100, matched: [...new Set(matched)] });
  }
  return out.sort((a, b) => b.score - a.score || a.asset.name.localeCompare(b.asset.name, 'de')).slice(0, opts.limit ?? 3);
}

/** Folder id → names of the folder and its parents (for matching "Reisen/Strand" folders). */
export function folderPaths(folders: { id: string; parent_id: string | null; name: string }[]): Map<string, string[]> {
  const byId = new Map(folders.map((f) => [f.id, f]));
  const out = new Map<string, string[]>();
  for (const f of folders) {
    const names: string[] = [];
    let cur: typeof f | undefined = f;
    for (let depth = 0; cur && depth < 10; depth++) {
      names.push(cur.name);
      cur = cur.parent_id ? byId.get(cur.parent_id) : undefined;
    }
    out.set(f.id, names);
  }
  return out;
}
