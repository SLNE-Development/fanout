/**
 * Browser QA harness (dev builds only, see README "Im Browser testen").
 *
 * When the Studio runs in a plain browser instead of the Tauri webview, this module stands in for the Tauri
 * IPC: every `invoke` goes to the local QA bridge (`scripts/qa-bridge.mjs`), which talks to a local Hub and the
 * `fanout` CLI. Events (`engine-progress`, `upload-progress`) arrive from the bridge as server-sent events, local
 * files are served by the bridge, and native file dialogs become a small in-page file list from the bridge's
 * test folder. `main.tsx` imports this file only behind `import.meta.env.DEV`, so production bundles never
 * contain it.
 */
import { emit } from '@tauri-apps/api/event';
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks';

const BRIDGE = (import.meta.env.VITE_QA_BRIDGE as string | undefined) ?? 'http://127.0.0.1:1430';

type Args = Record<string, unknown> | Uint8Array | undefined;
type DialogFilter = { name: string; extensions: string[] };
type TestFile = { path: string; name: string; size: number; dir: string };

async function bridge(cmd: string, args: Args): Promise<unknown> {
  const binaryArgs = args instanceof Uint8Array || args instanceof ArrayBuffer;
  const res = await fetch(`${BRIDGE}/invoke?cmd=${encodeURIComponent(cmd)}`, {
    method: 'POST',
    headers: { 'content-type': binaryArgs ? 'application/octet-stream' : 'application/json' },
    body: binaryArgs ? (args as BodyInit) : JSON.stringify(args ?? {}),
  }).catch(() => {
    throw { code: 'network', message: 'QA-Bridge nicht erreichbar – „pnpm --filter @fanout/studio qa:bridge“ starten.' };
  });
  if (res.headers.get('x-qa-binary') === '1') {
    if (!res.ok) throw { code: 'http', message: `QA-Bridge: Status ${res.status}` };
    return await res.arrayBuffer();
  }
  const text = await res.text();
  const value = text ? (JSON.parse(text) as unknown) : null;
  if (!res.ok) throw value;
  return value;
}

async function listFiles(filters: DialogFilter[] | undefined, directory: boolean): Promise<TestFile[]> {
  const ext = (filters ?? []).flatMap((f) => f.extensions).filter((e) => e !== '*');
  const res = await fetch(`${BRIDGE}/files?${new URLSearchParams({ ext: ext.join(','), dirs: directory ? '1' : '' })}`);
  return (await res.json()) as TestFile[];
}

/** In-page stand-in for the native open dialog: a list of files in the bridge's test folder. */
function pickFiles(files: TestFile[], multiple: boolean, title: string): Promise<string[] | null> {
  return new Promise((resolve) => {
    const overlay = document.createElement('div');
    overlay.setAttribute('data-qa-dialog', '');
    overlay.style.cssText =
      'position:fixed;inset:0;z-index:2147483647;background:rgba(0,0,0,.5);display:flex;align-items:center;justify-content:center;font:13px system-ui';
    const box = document.createElement('div');
    box.style.cssText = 'background:#fff;color:#111;border-radius:10px;width:min(560px,92vw);max-height:80vh;display:flex;flex-direction:column;box-shadow:0 10px 40px rgba(0,0,0,.4)';
    const head = document.createElement('div');
    head.style.cssText = 'padding:12px 16px;font-weight:600;border-bottom:1px solid #ddd';
    head.textContent = `QA: ${title}`;
    const list = document.createElement('div');
    list.style.cssText = 'overflow:auto;padding:6px 0;flex:1';
    const chosen = new Set<string>();
    const done = (value: string[] | null) => {
      overlay.remove();
      resolve(value);
    };
    if (files.length === 0) list.textContent = 'Keine passenden Dateien im Testordner.';
    for (const f of files) {
      const row = document.createElement('label');
      row.style.cssText = 'display:flex;gap:8px;align-items:center;padding:6px 16px;cursor:pointer';
      row.dataset.qaFile = f.name;
      const input = document.createElement('input');
      input.type = multiple ? 'checkbox' : 'radio';
      input.name = 'qa-file';
      input.onchange = () => {
        if (!multiple) chosen.clear();
        if (input.checked) chosen.add(f.path);
        else chosen.delete(f.path);
      };
      const text = document.createElement('span');
      text.textContent = `${f.dir ? `${f.dir}/` : ''}${f.name} · ${Math.round(f.size / 1024)} KB`;
      row.append(input, text);
      if (!multiple) row.ondblclick = () => done([f.path]);
      list.append(row);
    }
    const foot = document.createElement('div');
    foot.style.cssText = 'display:flex;justify-content:flex-end;gap:8px;padding:10px 16px;border-top:1px solid #ddd';
    const cancel = document.createElement('button');
    cancel.textContent = 'Abbrechen';
    cancel.onclick = () => done(null);
    const ok = document.createElement('button');
    ok.textContent = 'Öffnen';
    ok.dataset.qaOk = '';
    ok.onclick = () => done(chosen.size ? [...chosen] : null);
    for (const b of [cancel, ok]) b.style.cssText = 'padding:6px 12px;border-radius:6px;border:1px solid #bbb;background:#f5f5f5;cursor:pointer';
    foot.append(cancel, ok);
    box.append(head, list, foot);
    overlay.append(box);
    // Braces matter: a DOM0 handler returning false cancels the click (and the checkbox toggle).
    overlay.onclick = (e) => {
      if (e.target === overlay) done(null);
    };
    document.body.append(overlay);
  });
}

/**
 * In-page stand-in for the native save dialog: a file name for `<qa-ordner>/files/exports` (no `window.prompt`,
 * which blocks automated browsers). Scripts can press Enter or click `[data-qa-ok]`.
 */
function askFileName(defaultName: string): Promise<string | null> {
  return new Promise((resolve) => {
    const overlay = document.createElement('div');
    overlay.setAttribute('data-qa-dialog', '');
    overlay.style.cssText =
      'position:fixed;inset:0;z-index:2147483647;background:rgba(0,0,0,.5);display:flex;align-items:center;justify-content:center;font:13px system-ui';
    const form = document.createElement('form');
    form.style.cssText = 'background:#fff;color:#111;border-radius:10px;width:min(460px,92vw);padding:14px 16px;display:flex;flex-direction:column;gap:10px;box-shadow:0 10px 40px rgba(0,0,0,.4)';
    const head = document.createElement('div');
    head.style.cssText = 'font-weight:600';
    head.textContent = 'QA: Speichern unter (Testordner/exports)';
    const input = document.createElement('input');
    input.value = defaultName;
    input.setAttribute('aria-label', 'Dateiname');
    input.style.cssText = 'padding:6px 8px;border:1px solid #bbb;border-radius:6px;font:inherit';
    const foot = document.createElement('div');
    foot.style.cssText = 'display:flex;justify-content:flex-end;gap:8px';
    const cancel = document.createElement('button');
    cancel.type = 'button';
    cancel.textContent = 'Abbrechen';
    const ok = document.createElement('button');
    ok.type = 'submit';
    ok.textContent = 'Speichern';
    ok.dataset.qaOk = '';
    for (const b of [cancel, ok]) b.style.cssText = 'padding:6px 12px;border-radius:6px;border:1px solid #bbb;background:#f5f5f5;cursor:pointer';
    const done = (value: string | null) => {
      overlay.remove();
      resolve(value);
    };
    cancel.onclick = () => done(null);
    form.onsubmit = (e) => {
      e.preventDefault();
      done(input.value.trim() || null);
    };
    form.onkeydown = (e) => {
      if (e.key === 'Escape') done(null);
    };
    foot.append(cancel, ok);
    form.append(head, input, foot);
    overlay.append(form);
    document.body.append(overlay);
    input.focus();
    input.select();
  });
}

async function dialog(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  const options = (args.options ?? {}) as { multiple?: boolean; directory?: boolean; filters?: DialogFilter[]; defaultPath?: string; title?: string };
  switch (cmd) {
    case 'plugin:dialog|open': {
      const files = await listFiles(options.filters, !!options.directory);
      const picked = await pickFiles(files, !!options.multiple, options.title ?? (options.directory ? 'Ordner wählen' : 'Datei öffnen'));
      if (!picked) return null;
      return options.multiple ? picked : picked[0];
    }
    case 'plugin:dialog|save': {
      const name = await askFileName((options.defaultPath ?? 'export').split(/[\\/]/).pop() ?? 'export');
      if (!name) return null;
      return (await bridge('qa_output_path', { name })) as string;
    }
    case 'plugin:dialog|message':
      window.alert(String(args.message ?? ''));
      return 'Ok';
    case 'plugin:dialog|ask':
    case 'plugin:dialog|confirm':
      return window.confirm(String(args.message ?? ''));
    default:
      return null;
  }
}

/** Maps a browser drop to files of the same name in the test folder (browsers do not expose paths). */
function installDragDrop() {
  const position = (e: DragEvent) => ({ x: e.clientX, y: e.clientY });
  window.addEventListener('dragenter', (e) => {
    if (!e.dataTransfer?.types.includes('Files')) return;
    void emit('tauri://drag-enter', { paths: [], position: position(e) });
  });
  window.addEventListener('dragover', (e) => {
    if (!e.dataTransfer?.types.includes('Files')) return;
    e.preventDefault();
    void emit('tauri://drag-over', { position: position(e) });
  });
  window.addEventListener('dragleave', (e) => {
    if (e.relatedTarget === null) void emit('tauri://drag-leave', null);
  });
  window.addEventListener('drop', (e) => {
    if (!e.dataTransfer?.files.length) return;
    e.preventDefault();
    const names = new Set([...e.dataTransfer.files].map((f) => f.name));
    void listFiles(undefined, false).then((files) => {
      const paths = files.filter((f) => names.has(f.name)).map((f) => f.path);
      if (paths.length === 0) console.warn('[QA] Abgelegte Dateien liegen nicht im Testordner:', [...names]);
      void emit('tauri://drag-drop', { paths, position: position(e) });
    });
  });
  // Lets QA scripts simulate a drop by file name: window.__qaDrop(['clip.mp4'])
  (window as unknown as { __qaDrop: (names: string[]) => Promise<void> }).__qaDrop = async (names) => {
    const files = await listFiles(undefined, false);
    await emit('tauri://drag-drop', { paths: files.filter((f) => names.includes(f.name)).map((f) => f.path), position: { x: 400, y: 300 } });
  };
}

function installEvents() {
  const source = new EventSource(`${BRIDGE}/events`);
  source.onmessage = (msg) => {
    const { event, payload } = JSON.parse(msg.data as string) as { event: string; payload: unknown };
    void emit(event, payload);
  };
}

async function handle(cmd: string, args: Args): Promise<unknown> {
  const a = (args instanceof Uint8Array ? {} : (args ?? {})) as Record<string, unknown>;
  if (cmd.startsWith('plugin:dialog|')) return dialog(cmd, a);
  if (cmd === 'plugin:opener|open_url') {
    window.open(String(a.url), '_blank', 'noopener');
    return null;
  }
  if (cmd.startsWith('plugin:opener|')) {
    console.info('[QA] öffnen:', a);
    return null;
  }
  if (cmd === 'plugin:app|version') return '0.0.0-qa';
  if (cmd === 'plugin:app|name') return 'Fanout Studio (QA)';
  if (cmd === 'plugin:updater|check') return null;
  if (cmd.startsWith('plugin:process|')) {
    location.reload();
    return null;
  }
  if (cmd.startsWith('plugin:window|') || cmd.startsWith('plugin:webview|')) {
    if (cmd.endsWith('is_maximized') || cmd.endsWith('is_fullscreen') || cmd.endsWith('is_minimized')) return false;
    if (cmd.endsWith('|destroy') || cmd.endsWith('|close')) window.close();
    return null;
  }
  if (cmd.startsWith('plugin:')) {
    console.warn('[QA] Plugin-Aufruf ohne Nachbildung:', cmd, a);
    return null;
  }
  return bridge(cmd, args);
}

export function installQaShim() {
  mockWindows('main');
  mockIPC((cmd, args) => handle(cmd, args as Args), { shouldMockEvents: true });
  const internals = (window as unknown as { __TAURI_INTERNALS__: Record<string, unknown> }).__TAURI_INTERNALS__;
  // Path in the URL (not the query): callers append their own `?v=` cache busters.
  internals.convertFileSrc = (path: string) => `${BRIDGE}/file/${encodeURIComponent(path)}`;
  // The app must still treat this as "not a real Tauri window" where it asks (none does today).
  internals.__qaShim = true;
  installEvents();
  installDragDrop();
  console.info(`[QA] Browser-Testmodus aktiv – Aufrufe gehen an ${BRIDGE}`);
}
