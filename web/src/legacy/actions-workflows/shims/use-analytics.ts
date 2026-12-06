// Stand-in for the legacy `@gitvault-ui/use-analytics` package: this app sends no analytics events.
export function useAnalytics(_opts?: {optional?: boolean}) {
  return {sendAnalyticsEvent: (_type: string, _target?: unknown, _payload?: Record<string, unknown>) => {}}
}
