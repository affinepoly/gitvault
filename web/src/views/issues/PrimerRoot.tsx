/**
 * Primer scope for the issue and pull request views, until the app shell
 * provides one: loads the Primer primitives (light and dark themes) and
 * Primer CSS like the legacy app, and wraps children in Primer's
 * ThemeProvider + BaseStyles, following the shell's `<html data-color-mode>`
 * (absent means auto).
 */
import { BaseStyles, ThemeProvider } from '@primer/react';
import { useEffect, useState, type ReactNode } from 'react';
import '@primer/primitives/dist/css/primitives.css';
import '@primer/primitives/dist/css/functional/themes/light.css';
import '@primer/primitives/dist/css/functional/themes/dark.css';
import '@primer/css/dist/primer.css';
import './primer-root.css';

type Mode = 'auto' | 'day' | 'night';

function htmlMode(): Mode {
  const v = document.documentElement.getAttribute('data-color-mode');
  return v === 'light' ? 'day' : v === 'dark' ? 'night' : 'auto';
}

export function PrimerRoot({ children }: { children: ReactNode }) {
  const [mode, setMode] = useState<Mode>(htmlMode);
  useEffect(() => {
    const obs = new MutationObserver(() => setMode(htmlMode()));
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ['data-color-mode'] });
    return () => obs.disconnect();
  }, []);
  return (
    <ThemeProvider colorMode={mode} dayScheme="light" nightScheme="dark">
      <BaseStyles className="gv-primer-root">{children}</BaseStyles>
    </ThemeProvider>
  );
}
