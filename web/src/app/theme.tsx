import { useEffect, useState } from 'react';
import { Icon } from '../components/Icon';

/**
 * Light/dark: by default the OS preference applies (`prefers-color-scheme` in
 * tokens.css). The toggle sets `<html data-color-mode>` and remembers it.
 */
type Mode = 'auto' | 'light' | 'dark';
const KEY = 'gitvault.colorMode';

function load(): Mode {
  try {
    const v = localStorage.getItem(KEY);
    return v === 'light' || v === 'dark' ? v : 'auto';
  } catch {
    return 'auto';
  }
}

export function ThemeToggle() {
  const [mode, setMode] = useState<Mode>(load);
  useEffect(() => {
    const el = document.documentElement;
    if (mode === 'auto') el.removeAttribute('data-color-mode');
    else el.setAttribute('data-color-mode', mode);
    try {
      if (mode === 'auto') localStorage.removeItem(KEY);
      else localStorage.setItem(KEY, mode);
    } catch {
      /* storage unavailable */
    }
  }, [mode]);
  const next: Mode = mode === 'auto' ? 'light' : mode === 'light' ? 'dark' : 'auto';
  return (
    <button type="button" className="quiet" onClick={() => setMode(next)} aria-label={`Colour mode: ${mode}. Switch to ${next}.`} title={`Colour mode: ${mode}`}>
      <Icon name={mode === 'dark' ? 'moon' : 'sun'} />
      {mode === 'auto' ? 'Auto' : mode === 'light' ? 'Light' : 'Dark'}
    </button>
  );
}
