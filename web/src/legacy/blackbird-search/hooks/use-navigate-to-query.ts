// Legacy source: packages/blackbird-search/hooks/use-navigate-to-query.ts (only `shouldOpenInNewTab`).
export function shouldOpenInNewTab(e: React.MouseEvent | React.KeyboardEvent): boolean {
  return e.metaKey || e.ctrlKey || ('button' in e && e.button === 1)
}
