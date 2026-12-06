// Stand-in for the legacy focus-hint-context package: focus restoration after soft navigation is
// not tracked, so there is never a hint.
export const useFocusHint = (): {focusHint: string | null} => ({focusHint: null})
export const setFocusHint = (_hint: string): void => {}
