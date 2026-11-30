#!/usr/bin/env node
// QA bridge for running the Studio in a plain browser (dev only, see apps/studio/README.md "Im Browser testen").
//
// The browser shim (src/dev/qaShim.ts) sends every Tauri `invoke` here. Hub commands go to a LOCAL Hub with a
// bearer token that lives only in this process (normal login API, never the OS keyring). Local media commands
// are forwarded to the `fanout` CLI where it has an equivalent; the rest return realistic stubs.
//
//   node scripts/qa-bridge.mjs [--port 1430] [--dir <qa folder>] [--cli <fanout binary>]
//
// <qa folder>/files  test media shown in the file dialogs (put videos, images, music, fonts here)
// <qa folder>/files/exports  files "saved" through save dialogs
// <qa folder>/cache  frames, renders, downloads
import { spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const argv = process.argv.slice(2);
const arg = (name, fallback) => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 && argv[i + 1] ? argv[i + 1] : (process.env[`QA_${name.toUpperCase()}`] ?? fallback);
};
const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const PORT = Number(arg('port', '1430'));
const DIR = path.resolve(arg('dir', path.join(os.tmpdir(), 'fanout-qa')));
const FILES = path.join(DIR, 'files');
// Save dialogs write into the test folder ("exports"), so saved files show up in the open dialogs too.
const OUT = path.join(FILES, 'exports');
const CACHE = path.join(DIR, 'cache');
for (const d of [FILES, OUT, CACHE]) fs.mkdirSync(d, { recursive: true });
const EXE = process.platform === 'win32' ? '.exe' : '';
const CLI = arg('cli', [path.join(REPO, `target/release/fanout${EXE}`), path.join(REPO, `target/debug/fanout${EXE}`)].find((p) => fs.existsSync(p)) ?? '');

// ------------------------------------------------------------------------------------------------------------
// Helpers
// ------------------------------------------------------------------------------------------------------------

class AppError extends Error {
  constructor(code, message, status, detail) {
    super(message);
    this.body = { code, message, ...(status ? { status } : {}), ...(detail ? { detail } : {}) };
  }
}
const invalid = (message) => new AppError('invalid_input', message);

/** Only local Hubs: the bridge must never talk to a production Hub. */
function normalizeHub(input) {
  let raw = String(input ?? '').trim().replace(/\/+$/, '');
  if (!/^https?:\/\//.test(raw)) raw = `http://${raw}`;
  let url;
  try {
    url = new URL(raw);
  } catch {
    throw invalid('Ungültige Hub-Adresse.');
  }
  if (!['localhost', '127.0.0.1', '[::1]'].includes(url.hostname) && !url.hostname.endsWith('.localhost')) {
    throw invalid('QA-Bridge: nur lokale Hubs (localhost) sind erlaubt.');
  }
  return url.origin;
}

let session = null; // { hub_url, token }
const sseClients = new Set();
const emitEvent = (event, payload) => {
  const line = `data: ${JSON.stringify({ event, payload })}\n\n`;
  for (const res of sseClients) res.write(line);
};

async function hubFetch(pathname, init = {}) {
  if (!session) throw new AppError('unauthenticated', 'Nicht angemeldet – bitte erneut mit dem Hub verbinden.', 401);
  if (!pathname.startsWith('/api/') || pathname.includes('..')) throw invalid('Ungültiger API-Pfad.');
  let res;
  try {
    res = await fetch(session.hub_url + pathname, { ...init, headers: { ...init.headers, authorization: `Bearer ${session.token}` } });
  } catch {
    throw new AppError('network', 'Hub nicht erreichbar. Adresse und Netzwerk prüfen.');
  }
  if (res.status === 401) session = null;
  return res;
}

const parseBody = (text) => {
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
};

async function hubError(res) {
  const body = parseBody(await res.text());
  const e = body?.error;
  return new AppError(e?.code ?? 'http', e?.message ?? `Der Hub hat mit Status ${res.status} geantwortet.`, res.status);
}

async function download(pathname, target) {
  const res = await hubFetch(pathname);
  if (!res.ok) throw await hubError(res);
  fs.mkdirSync(path.dirname(target), { recursive: true });
  const buf = Buffer.from(await res.arrayBuffer());
  fs.writeFileSync(target, buf);
  return buf.length;
}

function mustExist(p) {
  if (typeof p !== 'string' || !p) throw invalid('Kein Pfad angegeben.');
  if (!fs.existsSync(p) || !fs.statSync(p).isFile()) throw new AppError('io', `Dateifehler: ${p} nicht gefunden`);
  return p;
}

const jobs = new Map(); // job id -> child process

/** Runs the fanout CLI; resolves stdout. Progress lines on stderr (`… 42 %`) become engine-progress events. */
function cli(args, { jobId, stage = 'render', input } = {}) {
  if (!CLI) throw new AppError('internal', 'fanout-CLI nicht gefunden – „cargo build -p fanout-cli --release“ ausführen oder --cli angeben.');
  return new Promise((resolve, reject) => {
    const child = spawn(CLI, args, { stdio: ['pipe', 'pipe', 'pipe'], env: { ...process.env, NO_COLOR: '1' } });
    if (jobId) jobs.set(jobId, child);
    let out = '';
    let err = '';
    child.stdout.on('data', (c) => (out += c));
    child.stderr.on('data', (c) => {
      err += c;
      const m = String(c).match(/(\d{1,3}) %/g);
      if (jobId && m) emitEvent('engine-progress', { job_id: jobId, stage, fraction: Math.min(1, Number(m.at(-1).replace(' %', '')) / 100) });
    });
    if (input) child.stdin.end(input);
    else child.stdin.end();
    child.on('error', (e) => reject(new AppError('internal', 'fanout-CLI konnte nicht gestartet werden.', undefined, String(e))));
    child.on('close', (code, signal) => {
      if (jobId) jobs.delete(jobId);
      if (signal || code === null) return reject(new AppError('canceled', 'Abgebrochen.'));
      if (code !== 0) {
        const last = err.trim().split(/\r?\n/).filter(Boolean).at(-1) ?? `Exit ${code}`;
        return reject(new AppError('engine', last.replace(/^Fehler:\s*/, ''), undefined, `fanout ${args.join(' ')}\n${err.slice(-2000)}`));
      }
      resolve(out);
    });
  });
}
const cliJson = async (args, opts) => JSON.parse(await cli(args, opts));

const tmpFile = (ext, contents) => {
  const p = path.join(CACHE, `tmp-${crypto.randomUUID()}${ext}`);
  fs.writeFileSync(p, contents);
  return p;
};

// ------------------------------------------------------------------------------------------------------------
// Local engine state (settings live in the bridge's QA folder, never in the real app data)
// ------------------------------------------------------------------------------------------------------------

const SETTINGS_FILE = path.join(DIR, 'settings.json');
const DEFAULT_SETTINGS = {
  ffmpeg_path: null,
  whisper_model: 'base',
  whisper_language: 'de',
  localai: { base_url: 'http://127.0.0.1:11434/v1', model: 'qwen3.5:4b', timeout_secs: 120, connect_timeout_secs: 5, allow_remote: false, thinking: false, temperature: 0.7, output_language: 'de' },
  media_folders: [FILES],
  picked_files: [],
  channel_defaults: {},
  subtitle_presets: [],
};
const loadSettings = () => {
  try {
    return { ...DEFAULT_SETTINGS, ...JSON.parse(fs.readFileSync(SETTINGS_FILE, 'utf8')) };
  } catch {
    return structuredClone(DEFAULT_SETTINGS);
  }
};
const saveSettings = (s) => (fs.writeFileSync(SETTINGS_FILE, JSON.stringify(s, null, 2)), s);

function ffmpegPaths() {
  const appData = process.env.APPDATA ?? path.join(os.homedir(), '.config');
  const dir = path.join(appData, 'de.fanout.studio', 'bin');
  const configured = loadSettings().ffmpeg_path;
  const ffmpeg = configured && fs.existsSync(configured) ? configured : path.join(dir, `ffmpeg${EXE}`);
  return { ffmpeg, ffprobe: path.join(path.dirname(ffmpeg), `ffprobe${EXE}`), found: fs.existsSync(ffmpeg) };
}

function ffmpegStatus() {
  const f = ffmpegPaths();
  return f.found
    ? { found: true, version: '9.0 (QA)', origin: 'data_dir', path: f.ffmpeg, problem: null, downloadable: false }
    : { found: false, version: null, origin: null, path: null, problem: { code: 'not_found', message: 'ffmpeg wurde nicht gefunden.' }, downloadable: true };
}

function runFfmpeg(args) {
  return new Promise((resolve) => {
    const child = spawn(ffmpegPaths().ffmpeg, ['-hide_banner', '-loglevel', 'error', '-y', ...args], { stdio: 'ignore' });
    child.on('close', (code) => resolve(code === 0));
    child.on('error', () => resolve(false));
  });
}

async function frames(file, times, width) {
  mustExist(file);
  const st = fs.statSync(file);
  const id = crypto.createHash('sha1').update(`${file}|${st.size}|${st.mtimeMs}|${width}`).digest('hex').slice(0, 16);
  const dir = path.join(CACHE, 'frames');
  fs.mkdirSync(dir, { recursive: true });
  // The CLI's `media frames` covers this, but one process per timeline thumbnail is slow; misses are pulled in
  // one CLI call, the rest comes from the cache.
  const missing = times.filter((t) => !fs.existsSync(path.join(dir, `${id}-${t}.jpg`)));
  if (missing.length) {
    const tmp = path.join(CACHE, `frames-${crypto.randomUUID()}`);
    try {
      const out = await cli(['media', 'frames', file, ...missing.flatMap((t) => ['--at', String(t)]), '--max-width', String(width), '--out-dir', tmp]);
      for (const line of out.split(/\r?\n/)) {
        const m = line.match(/^\s*(\d+) ms\s+(.+)$/);
        if (m && fs.existsSync(m[2].trim())) fs.renameSync(m[2].trim(), path.join(dir, `${id}-${m[1]}.jpg`));
      }
    } catch (e) {
      console.warn('frames:', e.body?.message ?? e);
    }
    fs.rmSync(tmp, { recursive: true, force: true });
  }
  return times.map((t) => {
    const p = path.join(dir, `${id}-${t}.jpg`);
    return fs.existsSync(p) ? p : null;
  });
}

// ------------------------------------------------------------------------------------------------------------
// Stubs for engine parts without a CLI equivalent
// ------------------------------------------------------------------------------------------------------------

function beatGrid(bpm, durationMs) {
  const beat = 60000 / bpm;
  const bar = beat * 4;
  const beats = [];
  for (let t = 0; t < durationMs; t += beat) beats.push(Math.round(t));
  const bars = beats.filter((_, i) => i % 4 === 0);
  const n = bars.length;
  const sec = (name, kind, from, len) => ({ name, kind, start_bar: from, bars: len, start_ms: Math.round(from * bar), end_ms: Math.round(Math.min(durationMs, (from + len) * bar)) });
  const intro = Math.min(4, Math.max(1, Math.floor(n / 6)));
  const outro = Math.min(4, Math.max(1, Math.floor(n / 6)));
  const sections = [sec('Intro', 'intro', 0, intro), sec('Hauptteil', 'drop', intro, Math.max(1, n - intro - outro)), sec('Outro', 'outro', Math.max(intro + 1, n - outro), outro)];
  return { bpm, beat_ms: beat, bar_ms: bar, beats_ms: beats, bars_ms: bars, sections, duration_ms: durationMs };
}

function songMeta(text) {
  const num = (re, d) => Number(text.match(re)?.[1] ?? d);
  const bpm = num(/\bbpm\s*[:=]?\s*([\d.]+)/i, 120);
  const seconds = num(/\b(?:seconds|length|dauer)\s*[:=]?\s*([\d.]+)/i, 30);
  return {
    text,
    title: text.match(/\btitle\s*[:=]?\s*"?([^"\n]+)"?/i)?.[1]?.trim() ?? 'Song',
    bpm,
    key: text.match(/\bkey\s*[:=]?\s*([A-G][#b]?)/i)?.[1] ?? 'A',
    scale: text.match(/\bscale\s*[:=]?\s*([a-z_]+)/i)?.[1] ?? 'minor',
    seed: num(/\bseed\s*[:=]?\s*(\d+)/i, 1),
    duration_ms: Math.round(seconds * 1000),
    grid: beatGrid(bpm, Math.round(seconds * 1000)),
  };
}

const STUB_WORDS = 'Heute zeige ich euch drei Tricks für schnellere Schnitte in eurem nächsten Video und am Ende gibt es noch einen Bonus'.split(' ');

function stubTranscript(durationMs) {
  const segments = [];
  const per = 380;
  let t = 400;
  while (t + per * 6 < durationMs) {
    const words = [];
    for (let i = 0; i < 7 && t + per < durationMs; i++, t += per) words.push({ start_ms: t, end_ms: t + per - 40, text: STUB_WORDS[(words.length + segments.length * 7) % STUB_WORDS.length], prob: 0.9 });
    segments.push({ start_ms: words[0].start_ms, end_ms: words.at(-1).end_ms, text: words.map((w) => w.text).join(' '), words });
    t += 700;
  }
  return { language: 'de', segments };
}

const STUB_CAPTION = {
  youtube: { title: 'Drei Schnitt-Tricks, die jeder kennen sollte', text: 'In diesem Video zeige ich drei Kniffe, mit denen ihr eure Videos schneller schneidet. Schreibt in die Kommentare, welcher euch am meisten hilft!', hashtags: ['schnitt', 'tutorial', 'videobearbeitung'] },
  tiktok: { title: null, text: 'Drei Schnitt-Tricks in 30 Sekunden ✂️ Welcher ist dein Favorit?', hashtags: ['schnitt', 'tutorial', 'fyp'] },
  instagram: { title: null, text: 'Schneller schneiden mit diesen drei Tricks ✂️ Speichern nicht vergessen!', hashtags: ['videoediting', 'tutorial', 'reels'] },
};

function sentimentOf(text) {
  const t = text.toLowerCase();
  if (/https?:|gewinn|klick hier|follow me/.test(t)) return 'spam';
  if (t.includes('?')) return 'question';
  if (/schlecht|langweilig|nervig|mies|schade/.test(t)) return 'negative';
  if (/super|toll|danke|klasse|genial|❤|🔥|stark/.test(t)) return 'positive';
  return 'neutral';
}

const toTranscript = (segments) => ({ language: 'de', segments: segments.map((s) => ({ start_ms: s.start_ms, end_ms: s.end_ms, text: s.text, words: [] })) });

// ------------------------------------------------------------------------------------------------------------
// Commands
// ------------------------------------------------------------------------------------------------------------

const commands = {
  // Session + Hub ---------------------------------------------------------------------------------------------
  async hub_probe({ hubUrl }) {
    const base = normalizeHub(hubUrl);
    try {
      const res = await fetch(`${base}/health`, { signal: AbortSignal.timeout(5000) });
      const body = parseBody(await res.text());
      return { hub_url: base, ok: res.ok && body?.status === 'ok', status: res.status };
    } catch {
      throw new AppError('network', 'Hub nicht erreichbar. Adresse und Netzwerk prüfen.');
    }
  },
  async login({ hubUrl, email, password }) {
    const base = normalizeHub(hubUrl);
    let res;
    try {
      res = await fetch(`${base}/api/auth/login`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ email: String(email).trim(), password }) });
    } catch {
      throw new AppError('network', 'Hub nicht erreichbar. Adresse und Netzwerk prüfen.');
    }
    const body = parseBody(await res.text());
    if (!res.ok) throw new AppError(body?.error?.code ?? 'http', body?.error?.message ?? `Der Hub hat mit Status ${res.status} geantwortet.`, res.status);
    session = { hub_url: base, token: body.token };
    return body.user;
  },
  async logout() {
    if (session) await hubFetch('/api/auth/logout', { method: 'POST' }).catch(() => undefined);
    session = null;
    return null;
  },
  async session() {
    if (!session) return null;
    const res = await hubFetch('/api/me');
    if (res.status === 401) return null;
    if (!res.ok) throw await hubError(res);
    return { hub_url: session.hub_url, me: await res.json() };
  },
  async api({ method, path: p, body }) {
    const res = await hubFetch(p, { method, ...(body != null ? { body: JSON.stringify(body), headers: { 'content-type': 'application/json' } } : {}) });
    return { status: res.status, body: parseBody(await res.text()) };
  },
  async upload({ uploadId, kind, filePath, query }) {
    const endpoint = { media: '/api/media', asset: '/api/assets' }[kind];
    if (!endpoint) throw invalid('Unbekanntes Upload-Ziel.');
    mustExist(filePath);
    const total = fs.statSync(filePath).size;
    const q = new URLSearchParams(Object.entries({ filename: path.basename(filePath), ...query }).filter(([, v]) => v));
    const types = { mp4: 'video/mp4', mov: 'video/quicktime', webm: 'video/webm', jpg: 'image/jpeg', jpeg: 'image/jpeg', png: 'image/png', webp: 'image/webp', gif: 'image/gif', mp3: 'audio/mpeg', wav: 'audio/wav', m4a: 'audio/mp4', ogg: 'audio/ogg', ttf: 'font/ttf', otf: 'font/otf', woff2: 'font/woff2', srt: 'application/x-subrip', vtt: 'text/vtt' };
    const type = types[path.extname(filePath).slice(1).toLowerCase()] ?? 'application/octet-stream';
    emitEvent('upload-progress', { upload_id: uploadId, sent: 0, total });
    const res = await hubFetch(`${endpoint}?${q}`, { method: 'POST', headers: { 'content-type': type }, body: fs.readFileSync(filePath) });
    emitEvent('upload-progress', { upload_id: uploadId, sent: total, total });
    return { status: res.status, body: parseBody(await res.text()) };
  },
  cancel_upload: () => null,
  save_download: ({ path: p, targetFile }) => download(p, targetFile),
  async cache_media({ path: p, cacheKey }) {
    const key = String(cacheKey).replace(/[^A-Za-z0-9._-]/g, '');
    if (!key || key.startsWith('.')) throw invalid('Ungültiger Cache-Schlüssel.');
    const target = path.join(CACHE, 'hub', key);
    if (!fs.existsSync(target) || fs.statSync(target).size === 0) await download(p, target);
    return target;
  },
  register_local_file: ({ path: p }) => (mustExist(p), null),
  file_size: ({ path: p }) => fs.statSync(mustExist(p)).size,
  qa_output_path: ({ name }) => path.join(OUT, path.basename(String(name))),

  // Engine ----------------------------------------------------------------------------------------------------
  engine_settings: () => loadSettings(),
  engine_save_settings: ({ settings }) => saveSettings({ ...settings, picked_files: loadSettings().picked_files }),
  engine_allow_file({ path: p }) {
    const s = loadSettings();
    if (!s.picked_files.includes(p)) s.picked_files.push(p);
    saveSettings(s);
    return null;
  },
  engine_paths: () => ({ data_dir: DIR, models_dir: path.join(process.env.APPDATA ?? DIR, 'de.fanout.studio', 'models'), cache_dir: CACHE }),
  engine_cancel({ jobId }) {
    const child = jobs.get(jobId);
    if (!child) return false;
    child.kill();
    return true;
  },

  // Media -----------------------------------------------------------------------------------------------------
  ffmpeg_status: () => ffmpegStatus(),
  ffmpeg_download: () => ffmpegStatus(),
  media_probe: ({ path: p }) => cliJson(['media', 'probe', mustExist(p), '--json']),
  media_analyze: ({ jobId, path: p }) => cliJson(['media', 'analyze', mustExist(p), '--full', '--json'], { jobId, stage: 'analyse' }),
  media_frames: ({ path: p, timesMs, maxWidth }) => frames(p, timesMs ?? [], Math.min(1920, Math.max(32, maxWidth ?? 160))),
  async media_render({ jobId, project, preset, output }) {
    const file = tmpFile('.json', JSON.stringify(project));
    const out = output ?? path.join(CACHE, 'renders', `${crypto.createHash('sha1').update(JSON.stringify(project) + preset).digest('hex').slice(0, 16)}-${preset}.mp4`);
    fs.mkdirSync(path.dirname(out), { recursive: true });
    try {
      const v = await cliJson(['media', 'render', file, '--preset', preset, '--out', out, '--json'], { jobId, stage: 'render' });
      return { output: out, preset, duration_ms: 0, width: 0, height: 0, warnings: [], hash: '', cached: false, ...v };
    } finally {
      fs.rmSync(file, { force: true });
    }
  },
  media_render_preview: (a) => commands.media_render({ ...a, preset: 'preview', output: null }),

  // Transcription ---------------------------------------------------------------------------------------------
  whisper_models: () => cliJson(['models', 'list', '--json']),
  whisper_download: async ({ jobId, modelId }) => (await cli(['models', 'download', modelId], { jobId, stage: 'download' }), cliJson(['models', 'list', '--json'])),
  whisper_delete: () => {
    throw invalid('QA-Bridge: Sprachmodelle werden im Browser-Testmodus nicht gelöscht.');
  },
  async transcribe_media({ jobId, path: p, request }) {
    mustExist(p);
    const s = loadSettings();
    const args = ['transcribe', p, '--model', request?.model ?? s.whisper_model, '--language', request?.language ?? s.whisper_language, '--out-dir', path.join(CACHE, 'transcripts'), '--json'];
    if (request?.initial_prompt) args.push('--prompt', request.initial_prompt);
    return (await cliJson(args, { jobId, stage: 'transcribe' })).transcript;
  },
  async transcript_export_file({ transcript, format, options }) {
    const dir = path.join(CACHE, 'subtitles', crypto.randomUUID());
    fs.mkdirSync(dir, { recursive: true });
    const file = path.join(dir, 'untertitel.json');
    fs.writeFileSync(file, JSON.stringify(transcript));
    const args = ['transcribe', file, `--${format}`, '--out-dir', dir, '--json'];
    if (options?.style) args.push('--style', JSON.stringify(options.style));
    const v = await cliJson(args);
    return v.subtitles?.[0] ?? path.join(dir, `untertitel.${format}`);
  },
  transcript_export: async (a) => fs.readFileSync(await commands.transcript_export_file(a), 'utf8'),
  async transcript_cut_suggestions({ transcript, options }) {
    const file = tmpFile('.json', JSON.stringify(transcript));
    try {
      const v = await cliJson(['cuts', file, ...(options?.soft_fillers === false ? [] : ['--soft']), '--json']);
      return Array.isArray(v) ? v : (v.suggestions ?? v.cuts ?? []);
    } finally {
      fs.rmSync(file, { force: true });
    }
  },
  font_family_name: ({ path: p }) => path.basename(mustExist(p)).replace(/\.[^.]+$/, '').replace(/[-_](Regular|Bold|Italic)$/i, ''),
  write_text_file({ path: p, contents }) {
    fs.mkdirSync(path.dirname(p), { recursive: true });
    fs.writeFileSync(p, contents);
    return null;
  },

  // Local AI (health/models/caption/chapters are real; the rest are stubs) ----------------------------------
  async localai_health({ config }) {
    const c = config ?? loadSettings().localai;
    let models;
    try {
      const res = await fetch(`${c.base_url.replace(/\/$/, '')}/models`, { signal: AbortSignal.timeout(3000) });
      models = (await res.json()).data.map((m) => m.id);
    } catch {
      throw new AppError('localai_unreachable', 'Lokale KI nicht gefunden – Ollama starten oder in den Einstellungen eine Adresse angeben.');
    }
    return { base_url: c.base_url, models, model_available: models.includes(c.model) };
  },
  localai_models: async (a) => (await commands.localai_health(a)).models,
  async localai_caption({ platform, request }) {
    const args = ['ai', 'caption', '--platform', platform, '--text', request.content || 'Video', '--json'];
    if (request.topic) args.push('--topic', request.topic);
    if (request.brand_voice) args.push('--voice', request.brand_voice);
    if (request.hashtags != null) args.push('--hashtags', String(request.hashtags));
    try {
      return await cliJson(args);
    } catch (e) {
      console.warn('caption via CLI failed, stub:', e.body?.message);
      return { platform, ...STUB_CAPTION[platform] };
    }
  },
  localai_title_variants: ({ count }) =>
    ['Drei Schnitt-Tricks, die jeder kennen sollte', 'So schneidest du doppelt so schnell', 'Der Schnitt-Trick, den keiner kennt', 'Schneller schneiden: 3 Profi-Kniffe', 'Nie wieder langsame Schnitte'].slice(0, count ?? 5),
  async localai_chapters({ segments }) {
    const file = tmpFile('.json', JSON.stringify(toTranscript(segments)));
    try {
      return await cliJson(['ai', 'chapters', file, '--json']);
    } catch (e) {
      console.warn('chapters via CLI failed, stub:', e.body?.message);
      const end = segments.at(-1)?.end_ms ?? 60000;
      return [{ start_ms: 0, title: 'Einleitung' }, { start_ms: Math.round(end / 3), title: 'Die Tricks' }, { start_ms: Math.round((2 * end) / 3), title: 'Bonus und Fazit' }];
    } finally {
      fs.rmSync(file, { force: true });
    }
  },
  localai_classify_comments: ({ comments }) => comments.map((c) => ({ id: c.id, sentiment: sentimentOf(c.text) })),
  localai_highlights: ({ segments, options }) =>
    [...segments]
      .sort((a, b) => b.energy - a.energy)
      .slice(0, options?.count ?? 3)
      .map((s, i) => ({ start_ms: s.start_ms, end_ms: Math.max(s.end_ms, s.start_ms + (options?.min_ms ?? 8000)), score: 0.9 - i * 0.1, hook: s.text.split(' ').slice(0, 6).join(' '), reason: 'Viel Energie und eine klare Aussage.' })),
  localai_broll_keywords: ({ segments }) => segments.slice(0, 8).map((s, index) => ({ index, start_ms: s.start_ms, end_ms: s.end_ms, keywords: s.text.split(' ').filter((w) => w.length > 5).slice(0, 2) })),

  // Claude -------------------------------------------------------------------------------------------------------
  claude_setup_status: () => ({ cli_path: CLI || null, cli_bundled: false, desktop_config_path: null, desktop_entry: null, desktop_up_to_date: false, claude_code_command: `claude mcp add fanout -- "${CLI || 'fanout'}" mcp` }),
  claude_desktop_install: ({ dryRun }) => ({ config_path: path.join(OUT, 'claude_desktop_config.json'), backup_path: null, diff: '+ "fanout": { "command": "fanout", "args": ["mcp"] }', changed: !dryRun, created: false, restart_needed: !dryRun }),

  // Synth --------------------------------------------------------------------------------------------------------
  synth_presets: () => cliJson(['synth', 'presets', '--json']),
  async synth_instantiate({ preset, params }) {
    const args = ['synth', 'preset', preset, '--text'];
    if (params?.seconds) args.push('--seconds', String(params.seconds));
    if (params?.bpm) args.push('--bpm', String(params.bpm));
    if (params?.key) args.push('--key', params.key);
    if (params?.intensity != null) args.push('--intensity', String(params.intensity));
    if (params?.variation != null) args.push('--variation', String(params.variation));
    const text = await cli(args);
    return { ...songMeta(text), ...(params?.seconds ? { duration_ms: params.seconds * 1000, grid: beatGrid(songMeta(text).bpm, params.seconds * 1000) } : {}) };
  },
  synth_check: ({ text }) => (text.trim() ? { ok: true, problems: [], song: songMeta(text) } : { ok: false, problems: [{ line: 1, column: 1, message: 'Der Song ist leer.', detail: 'empty' }], song: null }),
  synth_convert: ({ text }) => text,
  async synth_render({ jobId, text, seconds }) {
    const file = tmpFile('.song', text);
    const out = path.join(CACHE, 'music', `${crypto.createHash('sha1').update(text + seconds).digest('hex').slice(0, 16)}.wav`);
    fs.mkdirSync(path.dirname(out), { recursive: true });
    try {
      const v = await cliJson(['synth', 'render', file, ...(seconds ? ['--seconds', String(seconds)] : []), '--out', out, '--json'], { jobId, stage: 'render' });
      return { path: out, hash: '', cached: false, lufs: null, peak_db: null, ...v };
    } finally {
      fs.rmSync(file, { force: true });
    }
  },
  synth_beat_grid: ({ text }) => songMeta(text).grid,
  async synth_sfx({ markers, durationMs, seed }) {
    const out = path.join(CACHE, 'music', `sfx-${crypto.randomUUID()}.wav`);
    fs.mkdirSync(path.dirname(out), { recursive: true });
    const v = await cliJson(['synth', 'sfx', JSON.stringify(markers), '--duration-ms', String(durationMs), '--seed', String(seed ?? 1), '--out', out, '--json']);
    return { path: out, duration_ms: durationMs, hash: '', ...v };
  },
  synth_docs: () => cli(['synth', 'docs']),
  clip_sharpness: ({ timesMs }) => timesMs.map((t, i) => 60 + ((t / 97 + i * 13) % 80)),

  // Generated images (thumbnail studio) ------------------------------------------------------------------------
  save_generated_image: (_args, raw) => {
    const isPng = raw[0] === 0x89;
    const p = path.join(CACHE, 'generated', `${crypto.randomUUID()}.${isPng ? 'png' : 'jpg'}`);
    fs.mkdirSync(path.dirname(p), { recursive: true });
    fs.writeFileSync(p, raw);
    return p;
  },
  export_generated_image: ({ source, target }) => (fs.copyFileSync(mustExist(source), target), null),
};

// ------------------------------------------------------------------------------------------------------------
// HTTP server
// ------------------------------------------------------------------------------------------------------------

const MEDIA_EXT = /\.(mp4|mov|m4v|webm|mkv|jpg|jpeg|png|webp|gif|mp3|wav|m4a|aac|ogg|flac|ttf|otf|woff2?|srt|vtt|json|song|txt)$/i;

function listTestFiles(exts, dirs) {
  const out = [];
  const walk = (dir, rel) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, e.name);
      if (e.isDirectory()) {
        if (dirs) out.push({ path: full, name: e.name, size: 0, dir: rel });
        walk(full, rel ? `${rel}/${e.name}` : e.name);
      } else if (!dirs && MEDIA_EXT.test(e.name) && (!exts.length || exts.includes(path.extname(e.name).slice(1).toLowerCase()))) {
        out.push({ path: full, name: e.name, size: fs.statSync(full).size, dir: rel });
      }
    }
  };
  walk(FILES, '');
  if (dirs) out.unshift({ path: FILES, name: '(Testordner)', size: 0, dir: '' });
  return out;
}

const MIME = { mp4: 'video/mp4', m4v: 'video/mp4', mov: 'video/quicktime', webm: 'video/webm', jpg: 'image/jpeg', jpeg: 'image/jpeg', png: 'image/png', webp: 'image/webp', gif: 'image/gif', mp3: 'audio/mpeg', wav: 'audio/wav', m4a: 'audio/mp4', ogg: 'audio/ogg', ttf: 'font/ttf', otf: 'font/otf', woff2: 'font/woff2', vtt: 'text/vtt', srt: 'text/plain', ass: 'text/plain' };

function serveFile(req, res, file) {
  if (!file || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
    res.writeHead(404).end();
    return;
  }
  const size = fs.statSync(file).size;
  const type = MIME[path.extname(file).slice(1).toLowerCase()] ?? 'application/octet-stream';
  const range = req.headers.range?.match(/bytes=(\d*)-(\d*)/);
  if (range) {
    const start = range[1] ? Number(range[1]) : 0;
    const end = range[2] ? Math.min(Number(range[2]), size - 1) : size - 1;
    res.writeHead(206, { 'content-type': type, 'content-range': `bytes ${start}-${end}/${size}`, 'accept-ranges': 'bytes', 'content-length': end - start + 1 });
    fs.createReadStream(file, { start, end }).pipe(res);
  } else {
    res.writeHead(200, { 'content-type': type, 'accept-ranges': 'bytes', 'content-length': size });
    fs.createReadStream(file).pipe(res);
  }
}

const readBody = (req) =>
  new Promise((resolve) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => resolve(Buffer.concat(chunks)));
  });

http
  .createServer(async (req, res) => {
    res.setHeader('access-control-allow-origin', '*');
    res.setHeader('access-control-allow-headers', '*');
    res.setHeader('access-control-expose-headers', 'x-qa-binary');
    if (req.method === 'OPTIONS') return res.writeHead(204).end();
    const url = new URL(req.url, `http://127.0.0.1:${PORT}`);
    if (url.pathname === '/events') {
      res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache', connection: 'keep-alive' });
      res.write(': ok\n\n');
      sseClients.add(res);
      req.on('close', () => sseClients.delete(res));
      return;
    }
    if (url.pathname.startsWith('/file/')) return serveFile(req, res, decodeURIComponent(url.pathname.slice(6)));
    if (url.pathname === '/files') {
      const exts = (url.searchParams.get('ext') ?? '').split(',').filter(Boolean).map((e) => e.toLowerCase());
      res.writeHead(200, { 'content-type': 'application/json' });
      return res.end(JSON.stringify(listTestFiles(exts, url.searchParams.get('dirs') === '1')));
    }
    if (url.pathname !== '/invoke' || req.method !== 'POST') return res.writeHead(404).end();
    const cmd = url.searchParams.get('cmd') ?? '';
    const raw = await readBody(req);
    const isBinary = req.headers['content-type'] === 'application/octet-stream';
    const started = Date.now();
    try {
      if (cmd === 'api_bytes') {
        const { path: p } = JSON.parse(raw.toString() || '{}');
        const r = await hubFetch(p);
        if (!r.ok) throw await hubError(r);
        const buf = Buffer.from(await r.arrayBuffer());
        res.writeHead(200, { 'content-type': 'application/octet-stream', 'x-qa-binary': '1' });
        return res.end(buf);
      }
      const handler = commands[cmd];
      if (!handler) throw new AppError('internal', `QA-Bridge kennt den Befehl „${cmd}“ nicht.`);
      const value = await handler(isBinary ? {} : JSON.parse(raw.toString() || '{}'), raw);
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify(value ?? null));
      if (!['api', 'media_frames', 'session'].includes(cmd)) console.log(`${cmd} ok ${Date.now() - started} ms`);
    } catch (e) {
      const body = e instanceof AppError ? e.body : { code: 'internal', message: `Interner Fehler: ${e?.message ?? e}` };
      console.log(`${cmd} FEHLER ${body.code}: ${body.message}${body.detail ? `\n  ${body.detail.split('\n')[0]}` : ''}`);
      res.writeHead(400, { 'content-type': 'application/json' });
      res.end(JSON.stringify(body));
    }
  })
  .listen(PORT, '127.0.0.1', () => {
    console.log(`QA-Bridge auf http://127.0.0.1:${PORT}`);
    console.log(`  Testordner: ${FILES}`);
    console.log(`  fanout-CLI: ${CLI || '(nicht gefunden)'}`);
  });
