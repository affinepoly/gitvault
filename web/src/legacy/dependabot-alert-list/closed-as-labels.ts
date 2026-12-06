// Copied from /work/frontend/packages/dependabot-alert-list/models/closed-as-labels.ts (unchanged).
const CLOSED_AS_LABELS: Record<string, string> = {
  'fix-started': 'Fix started',
  'no-bandwidth': 'No bandwidth',
  'tolerable-risk': 'Tolerable risk',
  inaccurate: 'Inaccurate',
  'not-used': 'Not used',
  fixed: 'Fixed',
  'auto-dismissed': 'Auto-dismissed',
};

export const getClosedAsLabel = (slug: string, fallback = slug) => CLOSED_AS_LABELS[slug] ?? fallback;
