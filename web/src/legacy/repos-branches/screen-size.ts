// Local stand-in for the legacy `@gitvault-ui/screen-size` package (packages/screen-size):
// same breakpoints, read from the window width with a resize listener instead of a provider.
import {useSyncExternalStore} from 'react'

export const ScreenSize = {
  small: 1,
  medium: 544,
  large: 768,
  xlarge: 1012,
  xxlarge: 1280,
  xxxlarge: 1350,
  xxxxlarge: 1440,
} as const

export type ScreenSize = (typeof ScreenSize)[keyof typeof ScreenSize]

const breakpoints: readonly ScreenSize[] = Object.values(ScreenSize).sort((a, b) => b - a)

export function getCurrentSize(width: number): ScreenSize {
  return breakpoints.find(b => width >= b) ?? ScreenSize.small
}

function subscribe(notify: () => void) {
  window.addEventListener('resize', notify)
  return () => window.removeEventListener('resize', notify)
}

export function useScreenSize(): {screenSize: ScreenSize} {
  const screenSize = useSyncExternalStore(
    subscribe,
    () => getCurrentSize(window.innerWidth),
    () => ScreenSize.small,
  )
  return {screenSize}
}
