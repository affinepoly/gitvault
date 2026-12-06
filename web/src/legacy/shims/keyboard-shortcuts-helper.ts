/** Local equivalent of legacy `hotkey/keyboard-shortcuts-helper`: character shortcuts are on unless a meta tag disables them. */
export const areCharacterKeyShortcutsEnabled = () => {
  if (typeof document === 'undefined') return false;
  const pref = document.querySelector<HTMLMetaElement>('meta[name=keyboard-shortcuts-preference]');
  return pref ? pref.content === 'all' : true;
};
