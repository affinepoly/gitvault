import { useEffect, useState, type DependencyList, type ReactNode } from 'react';
import { Flash, Spinner } from '@primer/react';
import { ApiError } from '../api';

/** Error box showing the legacy `{message, documentation_url}` body as text. */
export function ErrorBox({ error }: { error: unknown }) {
  const err = error instanceof ApiError ? error : null;
  return (
    <Flash variant="danger" role="alert">
      <strong>{err?.status ? `Error ${err.status}: ` : 'Error: '}</strong>
      {error instanceof Error ? error.message : String(error)}
      {err?.documentationUrl ? (
        <span>
          {' ('}
          <a href={err.documentationUrl} rel="noreferrer">docs</a>
          {')'}
        </span>
      ) : null}
    </Flash>
  );
}

export type AsyncState<T> = { status: 'loading' } | { status: 'error'; error: unknown } | { status: 'ok'; data: T };

/** Run an async loader whenever `deps` change; stale results are dropped. */
export function useAsync<T>(load: () => Promise<T>, deps: DependencyList): AsyncState<T> {
  const [state, setState] = useState<AsyncState<T>>({ status: 'loading' });
  useEffect(() => {
    let live = true;
    setState({ status: 'loading' });
    // A loader that throws before returning its promise (an API path builder refusing `..`) lands
    // in the error state too.
    Promise.resolve()
      .then(load)
      .then(
      (data) => live && setState({ status: 'ok', data }),
      (error: unknown) => live && setState({ status: 'error', error }),
    );
    return () => {
      live = false;
    };
  }, deps);
  return state;
}

/** The loading state shared by data loaders and lazily loaded pages. */
export function Loading({ label = 'Loading…' }: { label?: string }) {
  return (
    <div className="d-flex flex-items-center flex-justify-center gap-2 py-6 fgColor-muted" aria-busy="true">
      <Spinner size="small" srText={null} />
      <span>{label}</span>
    </div>
  );
}

/** Render loading / error / data for an AsyncState. */
export function Async<T>({ state, label = 'Loading…', children }: { state: AsyncState<T>; label?: string; children: (data: T) => ReactNode }) {
  if (state.status === 'loading') return <Loading label={label} />;
  if (state.status === 'error') return <ErrorBox error={state.error} />;
  return <>{children(state.data)}</>;
}

export const firstLine = (msg: string) => msg.split('\n')[0] ?? '';
export const day = (iso: string) => new Date(iso).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
export const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
