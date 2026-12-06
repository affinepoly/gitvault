/**
 * Code splitting by route group. A group (Actions, Settings, pull requests, ...) re-exports its
 * page components from one `pages.ts` module; its route table stays in the main chunk and refers
 * to lazy stand-ins, so `import('./pages')` becomes one chunk loaded on the first visit.
 * `PageSuspense` (around the app routes and the repository outlet) shows the shared `Loading`
 * state while a chunk loads.
 */
import { lazy, Suspense, type ComponentType, type LazyExoticComponent, type ReactNode } from 'react';

import { Loading } from './common';

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- any props, as in React's own lazy() bound
type AnyComponent = ComponentType<any>;

/** `page('Name')` is a lazy component for the named export of the group module. */
export function lazyPages<M>(load: () => Promise<M>) {
  return <K extends keyof M>(name: K): LazyExoticComponent<M[K] & AnyComponent> =>
    lazy(async () => ({ default: (await load())[name] as M[K] & AnyComponent }));
}

export function PageSuspense({ children }: { children: ReactNode }) {
  return <Suspense fallback={<Loading />}>{children}</Suspense>;
}
