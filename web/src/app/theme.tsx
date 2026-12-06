import { useEffect, useState, type ReactNode } from 'react';
import { ThemeProvider } from '@primer/react/next';

/**
 * Colour mode, as in the legacy app: `<html data-color-mode data-light-theme data-dark-theme>`
 * selects the @primer/primitives theme CSS, and Primer's ThemeProvider (contextOnly) mirrors it.
 * Port of legacy `packages/react-core/use-color-modes.ts` and `BaseProviders.tsx`.
 * The chosen mode is kept in localStorage; index.html applies it before the first paint.
 */
export type Mode = 'auto' | 'light' | 'dark';
const KEY = 'gitvault.colorMode';

function readMode(): Mode {
  const v = document.documentElement.dataset.colorMode;
  return v === 'light' || v === 'dark' ? v : 'auto';
}

const scheme = (m: Mode) => (m === 'light' ? 'day' : m === 'dark' ? 'night' : 'auto');

/** Follow `data-color-mode` on `<html>` (legacy useColorModes). */
export function useColorMode(): Mode {
  const [mode, setModeState] = useState<Mode>(readMode);
  useEffect(() => {
    const el = document.documentElement;
    const observer = new MutationObserver(() => setModeState(readMode()));
    observer.observe(el, { attributes: true, attributeFilter: ['data-color-mode', 'data-light-theme', 'data-dark-theme'] });
    return () => observer.disconnect();
  }, []);
  return mode;
}

export function setColorMode(mode: Mode): void {
  document.documentElement.setAttribute('data-color-mode', mode);
  try {
    if (mode === 'auto') localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, mode);
  } catch {
    /* storage unavailable */
  }
}

export function AppThemeProvider({ children }: { children: ReactNode }) {
  const mode = useColorMode();
  const el = document.documentElement;
  return (
    <ThemeProvider colorMode={scheme(mode)} dayScheme={el.dataset.lightTheme ?? 'light'} nightScheme={el.dataset.darkTheme ?? 'dark'} contextOnly>
      {children}
    </ThemeProvider>
  );
}
