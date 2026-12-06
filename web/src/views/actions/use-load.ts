import { useEffect, useState, type DependencyList } from 'react';

export type LoadState<T> = { status: 'loading' | 'ok'; data?: T } | { status: 'error'; error: unknown; data?: T };

/**
 * Like `useAsync` (src/components/common.tsx), but keeps the last data while reloading, so a
 * refresh after cancel / re-run does not blank the page. `poll` (ms) reloads while it is set.
 */
export function useLoad<T>(load: () => Promise<T>, deps: DependencyList, poll?: number): LoadState<T> {
  const [state, setState] = useState<LoadState<T>>({ status: 'loading' });
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    setState((s) => ({ status: 'loading', data: s.data }));
    load().then(
      (data) => live && setState({ status: 'ok', data }),
      (error: unknown) => live && setState((s) => ({ status: 'error', error, data: s.data })),
    );
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  useEffect(() => {
    if (!poll) return;
    const t = setInterval(() => setTick((n) => n + 1), poll);
    return () => clearInterval(t);
  }, [poll]);
  useEffect(() => {
    if (tick === 0) return;
    let live = true;
    load().then(
      (data) => live && setState({ status: 'ok', data }),
      () => {},
    );
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tick]);
  return state;
}
