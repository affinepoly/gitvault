/**
 * Copy text to the clipboard, after the legacy packages/copy-to-clipboard (copy.ts and
 * use-copy-to-clipboard.ts). `navigator.clipboard` exists only on secure origins and its promise
 * rejects without a user gesture or permission; then (and on plain http, where it is undefined)
 * the text is copied from a hidden textarea with `document.execCommand('copy')`, as legacy's
 * fallback did. Never throws or rejects: it resolves to whether copying worked.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

function copyWithTextarea(text: string): boolean {
  if (typeof document === 'undefined' || !document.body) return false;
  const node = document.createElement('textarea');
  node.value = text;
  node.setAttribute('readonly', '');
  node.setAttribute('aria-hidden', 'true');
  node.style.position = 'fixed';
  node.style.top = '0';
  node.style.left = '0';
  node.style.width = '1px';
  node.style.height = '1px';
  node.style.opacity = '0';
  const active = document.activeElement as HTMLElement | null;
  document.body.appendChild(node);
  try {
    node.select();
    return document.execCommand('copy');
  } catch {
    return false;
  } finally {
    document.body.removeChild(node);
    active?.focus?.({ preventScroll: true });
  }
}

export async function copyText(text: string): Promise<boolean> {
  const clipboard = typeof navigator !== 'undefined' ? navigator.clipboard : undefined;
  if (clipboard?.writeText) {
    try {
      await clipboard.writeText(text);
      return true;
    } catch {
      /* permission denied or no user gesture: fall back */
    }
  }
  return copyWithTextarea(text);
}

const COPIED_MS = 2000;

/**
 * `copy(text?)` copies `textToCopy` (or the argument) and sets `copied` for two seconds when it
 * worked, for legacy's "Copied!" label and check icon.
 */
export function useCopyToClipboard(textToCopy?: string | (() => string)) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = useCallback(
    async (text?: string) => {
      const value = text ?? (typeof textToCopy === 'function' ? textToCopy() : (textToCopy ?? ''));
      const ok = await copyText(value);
      if (ok) {
        setCopied(true);
        clearTimeout(timer.current);
        timer.current = setTimeout(() => setCopied(false), COPIED_MS);
      }
      return ok;
    },
    [textToCopy],
  );
  return { copied, copy };
}
