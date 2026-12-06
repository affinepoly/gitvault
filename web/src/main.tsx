import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { HashRouter } from 'react-router-dom';

// Design system, as in the legacy frontend: @primer/primitives tokens (sizes, typography and the
// light/dark themes selected by <html data-color-mode>), @primer/css global classes, then
// @primer/react component styles (imported by the components), then our global rules.
import '@primer/primitives/dist/css/primitives.css';
import '@primer/primitives/dist/css/functional/themes/light.css';
import '@primer/primitives/dist/css/functional/themes/dark.css';
import '@primer/css/dist/core.css';
import '@primer/css/dist/product.css';
import './styles/global.css';

import { App } from './app/App';

const root = document.getElementById('root');
if (!root) throw new Error('#root missing');
createRoot(root).render(
  <StrictMode>
    {/* Hash routing: no server rewrite needed. Public paths: see src/app/paths.ts. */}
    <HashRouter>
      <App />
    </HashRouter>
  </StrictMode>,
);
