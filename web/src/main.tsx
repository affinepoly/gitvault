import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { HashRouter } from 'react-router-dom';
import { App } from './app/App';
import './style.css';

const root = document.getElementById('root');
if (!root) throw new Error('#root missing');
createRoot(root).render(
  <StrictMode>
    {/* Hash routing keeps the pre-React URLs (`#/repo/{id}/code?...`) and needs no server rewrite. */}
    <HashRouter>
      <App />
    </HashRouter>
  </StrictMode>,
);
