import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    assetsDir: 'assets',
  },
  server: {
    port: 5173,
    proxy: {
      '/api': { target: 'http://127.0.0.1:18080', ws: true },
      '/mcp': 'http://127.0.0.1:18080',
      '/livez': 'http://127.0.0.1:18080',
      '/healthz': 'http://127.0.0.1:18080',
      '/readyz': 'http://127.0.0.1:18080',
      '/status': 'http://127.0.0.1:18080',
    },
  },
});
