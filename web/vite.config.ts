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
  // Absolute asset URLs: the app routes real paths (/dev/hello/pull/3), so index.html is served for
  // deep URLs and must not resolve /assets relative to them.
  base: '/',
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
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    cssMinify: 'lightningcss',
    rolldownOptions: {
      output: {
        // Route groups are lazy (src/components/lazy.tsx). What the first page needs (shell, code
        // view) is split into a few initial chunks by library family instead of dozens of small
        // shared ones; code shared only by lazy groups is merged into chunks of at least 20 kB.
        codeSplitting: {
          groups: [
            { name: 'react', test: /node_modules[\\/](react|react-dom|scheduler|react-router|react-router-dom|cookie|set-cookie-parser)[\\/]/, tags: ['$initial'], priority: 4 },
            { name: 'icons', test: /node_modules[\\/]@primer[\\/]octicons-react[\\/]/, tags: ['$initial'], priority: 4 },
            { name: 'primer', test: /node_modules[\\/](@primer|@github|@oddbird|@tanstack|@lit-labs)[\\/]/, tags: ['$initial'], priority: 3 },
            { name: 'vendor', test: /node_modules[\\/]/, tags: ['$initial'], priority: 2 },
            { name: 'app', tags: ['$initial'], priority: 1 },
            { name: 'shared', minShareCount: 2, minSize: 20_000 },
          ],
        },
      },
    },
  },
  test: { include: ['src/**/*.test.ts', 'scripts/**/*.test.mjs'], environment: 'node' },
});
