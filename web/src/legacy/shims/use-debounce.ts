/** Local equivalent of legacy `use-debounce`: a stable debounced callback. */
import { useEffect, useMemo, useRef } from 'react';

export function useDebounce<A extends unknown[]>(fn: (...args: A) => void, wait: number): (...args: A) => void {
  const fnRef = useRef(fn);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => {
    fnRef.current = fn;
  }, [fn]);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return useMemo(
    () =>
      (...args: A) => {
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => fnRef.current(...args), wait);
      },
    [wait],
  );
}
