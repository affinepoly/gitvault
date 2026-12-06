import { useRef, type DependencyList } from 'react';
import { useAsync, type AsyncState } from '../../components/common';

/**
 * `useAsync` that keeps showing the previous data while a reload (same key) is
 * in flight, so dismissing or reopening an alert does not flash the loading state.
 */
export function useStickyAsync<T>(load: () => Promise<T>, key: string, deps: DependencyList): AsyncState<T> {
  const state = useAsync(load, [key, ...deps]);
  const last = useRef<{ key: string; data: T } | null>(null);
  if (state.status === 'ok') last.current = { key, data: state.data };
  if (state.status === 'loading' && last.current?.key === key) return { status: 'ok', data: last.current.data };
  return state;
}
