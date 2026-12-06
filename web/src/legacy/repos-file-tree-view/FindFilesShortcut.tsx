/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/components/FindFilesShortcut.tsx.
 * Changed: the `code-view:find-files` GlobalCommands binding (key `t`) is a plain document
 * keydown listener; it honours the character-shortcut preference and ignores typing in fields.
 * Analytics dropped.
 */
import type React from 'react';
import { useEffect, useEffectEvent } from 'react';

import { areCharacterKeyShortcutsEnabled } from '../shims/keyboard-shortcuts-helper';

const isTyping = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName));

export function FindFilesShortcut({
  inputRef,
  onFindFilesShortcut,
}: {
  inputRef: React.RefObject<HTMLInputElement | null> | null;
  onFindFilesShortcut?: () => void;
}) {
  const onShortcut = useEffectEvent(() => {
    onFindFilesShortcut?.();
    inputRef?.current?.focus();
  });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 't' || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || e.defaultPrevented) return;
      if (isTyping(e.target) || !areCharacterKeyShortcutsEnabled()) return;
      e.preventDefault();
      onShortcut();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  return null;
}
