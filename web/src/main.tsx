import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { BrowserRouter } from 'react-router-dom';

// Design system, as in the legacy frontend: the cascade layer order with @primer/css in the lowest
// layer (styles/layers.css, first so the order is declared before any layered rule),
// @primer/primitives tokens (sizes, typography and the light/dark themes selected by
// <html data-color-mode>), @primer/react component styles (imported by the components, unlayered),
// then our global rules.
import './styles/layers.css';
import '@primer/primitives/dist/css/primitives.css';
import '@primer/primitives/dist/css/functional/themes/light.css';
import '@primer/primitives/dist/css/functional/themes/dark.css';
import './styles/global.css';

import { App } from './app/App';
import { installMockFetch, mockEnabled } from './mock';
import { upgradeLegacyHashUrl } from './app/navigation';

// Dev-only mock data for endpoints the server does not mount yet (VITE_GITVAULT_MOCK=1). The mock
// modules are loaded before the first render, but not with a top-level await: they import shared
// modules from this entry chunk, and awaiting them while the entry is still evaluating would
// deadlock the chunk graph.
async function start() {
  if (mockEnabled()) {
    await import('./mock/accounts');
    (await import('./api/mocks/settings')).registerSettingsMocks();
    (await import('./api/mocks/reviews')).registerReviewMocks();
    (await import('./api/mocks')).registerIssueAndPullMocks();
    (await import('./api/mocks/repo-tabs')).registerRepoTabMocks();
    installMockFetch();
  }

  // Old `#/owner/repo/...` bookmarks: move the path out of the hash before the router reads it.
  upgradeLegacyHashUrl();
  const root = document.getElementById('root');
  if (!root) throw new Error('#root missing');
  createRoot(root).render(
    <StrictMode>
      {/* Browser-history routing with the legacy web paths (src/app/paths.ts); the server answers
          unknown paths with index.html (dev_server.py SPA fallback). */}
      <BrowserRouter>
        <App />
      </BrowserRouter>
    </StrictMode>,
  );
}

void start();
