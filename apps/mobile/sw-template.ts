/**
 * Source of the service worker (`/m/sw.js`), generated at build time with the list of build files.
 *
 * It caches the app shell only (index.html, the hashed JS/CSS, icons, manifest) – never API responses, media
 * streams or anything outside `/m/`. Navigations go to the network first and fall back to the cached
 * index.html when offline. A new version waits until the page asks it to take over (update prompt).
 */
export function serviceWorkerSource(version: string, shell: string[]): string {
  return `// Fanout mobile – generated, do not edit.
const VERSION = ${JSON.stringify(version)};
const CACHE = 'fanout-mobile-shell-' + VERSION;
const BASE = '/m/';
const SHELL = ${JSON.stringify(shell)};

self.addEventListener('install', (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(SHELL.map((path) => BASE + path).concat([BASE]))));
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((key) => key.startsWith('fanout-mobile-shell-') && key !== CACHE).map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('message', (event) => {
  if (event.data && event.data.type === 'SKIP_WAITING') self.skipWaiting();
});

function isShellRequest(url) {
  if (url.origin !== self.location.origin || !url.pathname.startsWith(BASE)) return false;
  // Never the API, signed media or anything that is not a build file.
  return !url.pathname.startsWith('/api/') && !url.pathname.startsWith('/public/');
}

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (!isShellRequest(url)) return;

  if (request.mode === 'navigate') {
    // Network first, so a fresh index.html (new build) wins; offline: the cached shell.
    event.respondWith(
      fetch(request).catch(() => caches.open(CACHE).then((cache) => cache.match(BASE)).then((hit) => hit || Response.error())),
    );
    return;
  }

  const path = url.pathname.slice(BASE.length);
  if (!SHELL.includes(path)) return;
  event.respondWith(caches.open(CACHE).then((cache) => cache.match(request).then((hit) => hit || fetch(request))));
});
`;
}
