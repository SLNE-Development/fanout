import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

const hub = 'http://localhost:8080';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    port: 5173,
    proxy: {
      '/api': hub,
      '/oauth': hub,
      '/health': hub,
      '/public': hub,
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
});
