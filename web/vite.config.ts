import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

// `/api/*` is proxied to the backend with the `/api` prefix removed, like dev_server.py.
const upstream = (process.env.GITVAULT_UPSTREAM ?? 'http://127.0.0.1:8080').replace(/\/$/, '');
const proxy = {
  '/api': { target: upstream, changeOrigin: true, rewrite: (p: string) => p.replace(/^\/api/, '') },
};

export default defineConfig({
  plugins: [react()],
  // Relative asset URLs, so dist/ can be served from any path.
  base: './',
  resolve: {
    // Imported legacy sources keep their `import {clsx} from 'clsx'`; a local shim answers it.
    alias: { clsx: fileURLToPath(new URL('./src/legacy/shims/clsx.ts', import.meta.url)) },
  },
  css: {
    // Legacy CSS modules use nesting and `@custom-media --viewportRange-*`; Lightning CSS compiles both.
    transformer: 'lightningcss',
    // `grid: false`: keep grid-template-areas / grid-area names global. Lightning CSS hashes them per
    // module by default, which breaks legacy components whose areas span modules (list-view ListItem).
    // `container: false`: same for `@container` names (the issue viewer declares `issueViewerContainer`
    // in one module and queries it from the timeline, comment and header modules).
    lightningcss: { drafts: { customMedia: true }, cssModules: { grid: false, container: false } },
  },
  server: { host: '127.0.0.1', port: 5173, strictPort: true, proxy },
  preview: { host: '127.0.0.1', port: 4173, proxy },
  build: { outDir: 'dist', emptyOutDir: true, cssMinify: 'lightningcss' },
  test: { include: ['src/**/*.test.ts', 'scripts/**/*.test.mjs'], environment: 'node' },
});
