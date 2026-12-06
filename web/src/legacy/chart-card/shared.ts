/**
 * Legacy source: packages/chart-card/shared.ts (unchanged apart from the React 19 props cast),
 * plus `chartHeights` from packages/chart-card/ChartCard/Chart.tsx.
 */
import type React from 'react';

export function getNodeText(node: React.ReactNode): string {
  switch (typeof node) {
    case 'string':
    case 'number':
      return node.toString();
    case 'object':
      if (Array.isArray(node)) {
        return node.map(getNodeText).join('');
      } else if (node !== null && 'props' in node) {
        return getNodeText((node.props as { children?: React.ReactNode }).children);
      } else {
        return '';
      }
    default:
      return '';
  }
}

export type Size = 'xl' | 'large' | 'medium' | 'small' | 'sparkline' | number;

/** Legacy ChartCard/Chart.tsx `chartHeights` (pixels). */
export const chartHeights: { [size in Exclude<Size, number>]: number } = {
  xl: 432,
  large: 320,
  medium: 256,
  small: 128,
  sparkline: 128,
};

export const heightOf = (size: Size): number => (typeof size === 'number' ? size : chartHeights[size]);
