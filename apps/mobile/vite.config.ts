import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig, type Plugin } from 'vite';
import { serviceWorkerSource } from './sw-template';

/** Hub for the dev proxy; `HUB_URL=http://localhost:8094 pnpm dev` points it elsewhere. */
const hub = process.env.HUB_URL ?? 'http://localhost:8080';

/** Small, stable string hash (FNV-1a) – the cache version changes whenever a build file name changes. */
function hash(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16);
}

/** Emits `sw.js` with the list of app shell files of this build. */
function serviceWorker(): Plugin {
  return {
    name: 'fanout-service-worker',
    apply: 'build',
    generateBundle(_options, bundle) {
      // Fonts: only the woff2 files of the scripts German needs; the rest still load on demand (uncached).
      const built = Object.keys(bundle).filter(
        (file) => !file.endsWith('.map') && !file.endsWith('.woff') && !/(cyrillic|greek|vietnamese|thai)/.test(file),
      );
      const fromPublic = ['manifest.webmanifest', 'favicon.svg', 'icons/icon-192.png', 'icons/icon-512.png', 'icons/apple-touch-icon.png'];
      const shell = [...new Set([...built, ...fromPublic])].sort();
      this.emitFile({ type: 'asset', fileName: 'sw.js', source: serviceWorkerSource(hash(shell.join('|')), shell) });
    },
  };
}

declare const process: { env: Record<string, string | undefined> };

export default defineConfig({
  base: '/m/',
  plugins: [react(), tailwindcss(), serviceWorker()],
  server: {
    port: 5174,
    proxy: {
      '/api': hub,
      '/health': hub,
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
});
