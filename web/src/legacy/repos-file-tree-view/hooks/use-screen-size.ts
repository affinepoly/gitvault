/*
 * Local equivalent of the legacy `@gitvault-ui/screen-size` package (ScreenSize constants from
 * screen-size-constants.ts, `useScreenSize`). Changed: no provider; a module-level
 * `useSyncExternalStore` over `matchMedia` breakpoints replaces ScreenSizeProvider/ScreenSizeStore.
 */
import { useSyncExternalStore } from 'react';

export const ScreenSize = {
  small: 1,
  medium: 544,
  large: 768,
  xlarge: 1012,
  xxlarge: 1280,
  xxxlarge: 1350,
  xxxxlarge: 1440,
} as const;

export type ScreenSize = (typeof ScreenSize)[keyof typeof ScreenSize];

const breakpoints: readonly ScreenSize[] = [
  ScreenSize.xxxxlarge,
  ScreenSize.xxxlarge,
  ScreenSize.xxlarge,
  ScreenSize.xlarge,
  ScreenSize.large,
  ScreenSize.medium,
  ScreenSize.small,
];

function getSnapshot(): ScreenSize {
  if (typeof window === 'undefined') return ScreenSize.small;
  return breakpoints.find((b) => window.matchMedia(`(min-width: ${b}px)`).matches) ?? ScreenSize.small;
}

function subscribe(notify: () => void) {
  const queries = breakpoints.map((b) => window.matchMedia(`(min-width: ${b}px)`));
  for (const q of queries) q.addEventListener('change', notify);
  return () => {
    for (const q of queries) q.removeEventListener('change', notify);
  };
}

export function useScreenSize(): { screenSize: ScreenSize } {
  const screenSize = useSyncExternalStore(subscribe, getSnapshot, () => ScreenSize.small);
  return { screenSize };
}
