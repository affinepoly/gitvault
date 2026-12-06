/**
 * Legacy source: packages/chart-card/ChartCard/context.ts.
 * Changed: the Highcharts chart ref is replaced by `table`/`setTable`, which the SVG renderer
 * fills with the rows Highcharts' `getDataRows()` used to provide (View as table, Download CSV).
 */
import { createContext } from 'react';
import type { Size } from '../shared';

export interface ChartTable {
  header: string[];
  rows: Array<Array<string | number>>;
}

export interface ContextProps {
  title: string;
  setTitle: (title: string) => void;
  description: string;
  setDescription: (description: string) => void;
  size: Size;
  table: ChartTable | null;
  setTable: (table: ChartTable | null) => void;
}

export default createContext<ContextProps>({} as ContextProps);
