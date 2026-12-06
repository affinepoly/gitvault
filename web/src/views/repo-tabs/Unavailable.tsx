/**
 * Shared states for the Actions, Projects, Wiki, Security and Insights tabs.
 *
 * Their endpoints are implemented in crates that gitvault-server does not mount
 * yet, so a 404 (or 501) from the real server is expected: it shows a calm
 * "not available yet" blankslate instead of the red error box.
 */
import { ToolsIcon, type Icon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';
import type { ReactNode } from 'react';
import { ApiError } from '../../api';
import { Async, ErrorBox, type AsyncState } from '../../components/common';

/** True when the server does not serve the endpoint (yet). */
export const isNotServed = (e: unknown): boolean => e instanceof ApiError && (e.status === 404 || e.status === 501);

export function NotAvailableYet({ what, icon: IconC = ToolsIcon, children }: { what: string; icon?: Icon; children?: ReactNode }) {
  return (
    <Blankslate border spacious>
      <Blankslate.Visual>
        <IconC size="medium" />
      </Blankslate.Visual>
      <Blankslate.Heading>{what} is not available yet</Blankslate.Heading>
      <Blankslate.Description>{children ?? 'This GitVault server does not serve this data yet.'}</Blankslate.Description>
    </Blankslate>
  );
}

/** `Async`, but a 404/501 renders `NotAvailableYet` instead of an error. */
export function TabAsync<T>({ state, what, icon, label, children }: { state: AsyncState<T>; what: string; icon?: Icon; label?: string; children: (data: T) => ReactNode }) {
  if (state.status === 'error') return isNotServed(state.error) ? <NotAvailableYet what={what} icon={icon} /> : <ErrorBox error={state.error} />;
  return (
    <Async state={state} label={label}>
      {children}
    </Async>
  );
}
