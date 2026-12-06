// Reconstructed: packages/action-bar/src/types.ts (type-only module, not in the bundle dump).
import type { ReactNode } from 'react';

export type Density = 'none' | 'condensed' | 'normal' | 'spacious';

export type Action = {
  key: string;
  /** Render the action; `isOverflowMenu` is true when it is rendered in the overflow menu. */
  render: (isOverflowMenu: boolean) => ReactNode;
};

export type StaticMenuAction = {
  key: string;
  render: () => ReactNode;
};
