import { useEffect, useState, type DependencyList, type ReactNode } from 'react';
import { Spinner } from '@primer/react';
import { ApiError, type Commit } from '../api';
import { Icon } from './Icon';

/** Error box showing the legacy `{message, documentation_url}` body as text. */
export function ErrorBox({ error }: { error: unknown }) {
  const err = error instanceof ApiError ? error : null;
  return (
    <div className="flash-error-box" role="alert">
      <strong>{err?.status ? `Error ${err.status}: ` : 'Error: '}</strong>
      {error instanceof Error ? error.message : String(error)}
      {err?.documentationUrl ? (
        <span>
          {' ('}
          <a href={err.documentationUrl} rel="noreferrer">docs</a>
          {')'}
        </span>
      ) : null}
    </div>
  );
}

export type AsyncState<T> = { status: 'loading' } | { status: 'error'; error: unknown } | { status: 'ok'; data: T };

/** Run an async loader whenever `deps` change; stale results are dropped. */
export function useAsync<T>(load: () => Promise<T>, deps: DependencyList): AsyncState<T> {
  const [state, setState] = useState<AsyncState<T>>({ status: 'loading' });
  useEffect(() => {
    let live = true;
    setState({ status: 'loading' });
    load().then(
      (data) => live && setState({ status: 'ok', data }),
      (error: unknown) => live && setState({ status: 'error', error }),
    );
    return () => {
      live = false;
    };
  }, deps);
  return state;
}

/** Render loading / error / data for an AsyncState. */
export function Async<T>({ state, label = 'Loading…', children }: { state: AsyncState<T>; label?: string; children: (data: T) => ReactNode }) {
  if (state.status === 'loading')
    return (
      <div className="d-flex flex-items-center flex-justify-center gap-2 py-6 fgColor-muted" aria-busy="true">
        <Spinner size="small" srText={null} />
        <span>{label}</span>
      </div>
    );
  if (state.status === 'error') return <ErrorBox error={state.error} />;
  return <>{children(state.data)}</>;
}

export const Sha = ({ sha, len = 7 }: { sha: string; len?: number }) => <span className="sha">{sha.slice(0, len)}</span>;
export const firstLine = (msg: string) => msg.split('\n')[0] ?? '';
export const day = (iso: string) => new Date(iso).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
export const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** Commit row in the legacy LatestCommit / commit list layout. */
export function CommitRow({ commit: c, className = 'Box-row' }: { commit: Commit; className?: string }) {
  const msg = firstLine(c.commit.message);
  return (
    <li className={className}>
      <Icon name="git-commit" />
      <span className="author">{c.commit.author.name}</span>
      <span className="grow truncate" title={msg}>{msg}</span>
      <Sha sha={c.sha} />
      <span className="muted hide-on-mobile">{day(c.commit.author.date)}</span>
    </li>
  );
}
