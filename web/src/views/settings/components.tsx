/**
 * Building blocks shared by the repository settings pages. The legacy pages are Rails ERB with
 * Primer ViewComponents (Primer::Beta::Subhead, Primer::Beta::BorderBox, `.form-group`,
 * `.form-checkbox`, Primer::Beta::Blankslate); these are their React equivalents with the same
 * sizes (CSS in components.module.css).
 *
 * Data: `useSettingsData` wraps `useAsync`. When the server does not serve an endpoint yet (404,
 * or 501), pages render `<NotAvailable>` (a calm blankslate) instead of a red error.
 */
import { ToolsIcon } from '@primer/octicons-react';
import { Blankslate } from '@primer/react/experimental';
import type { DependencyList, ReactNode } from 'react';

import { ApiError } from '../../api';
import { Async, useAsync, type AsyncState } from '../../components/common';
import { clsx } from '../../legacy/shims/clsx';
import s from './components.module.css';

export { s as settingsStyles };

/** Primer::Beta::Subhead. `spacious` adds the 40px top margin, `hideBorder` drops the rule. */
export function Subhead({
  children,
  description,
  actions,
  spacious,
  hideBorder,
  danger,
  id,
  as: H = 'h2',
}: {
  children: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  spacious?: boolean;
  hideBorder?: boolean;
  danger?: boolean;
  id?: string;
  as?: 'h1' | 'h2' | 'h3';
}) {
  return (
    <div className={clsx(s.subhead, spacious && s.subheadSpacious, hideBorder && s.subheadNoBorder)}>
      <H id={id} className={clsx(s.subheadHeading, danger && s.subheadHeadingDanger)}>
        {children}
      </H>
      {actions ? <div className={s.subheadActions}>{actions}</div> : null}
      {description ? <div className={s.subheadDescription}>{description}</div> : null}
    </div>
  );
}

/** Primer::Beta::BorderBox with optional header and footer; children are the rows. */
export function BorderBox({
  header,
  footer,
  danger,
  children,
  className,
  as: Tag = 'div',
}: {
  header?: ReactNode;
  footer?: ReactNode;
  danger?: boolean;
  children?: ReactNode;
  className?: string;
  as?: 'div' | 'ul' | 'section';
}) {
  return (
    <div className={clsx(s.box, danger && s.boxDanger, className)}>
      {header ? <div className={s.boxHeader}>{header}</div> : null}
      {Tag === 'ul' ? <ul className={s.boxList}>{children}</ul> : children}
      {footer ? <div className={s.boxFooter}>{footer}</div> : null}
    </div>
  );
}

export function BoxRow({ children, className, as: Tag = 'div' }: { children: ReactNode; className?: string; as?: 'div' | 'li' }) {
  return <Tag className={clsx(s.boxRow, className)}>{children}</Tag>;
}

/** `p.note` under form fields. */
export function Note({ children, id }: { children: ReactNode; id?: string }) {
  return (
    <p className={s.note} id={id}>
      {children}
    </p>
  );
}

/** True when the server does not serve the endpoint yet (not mounted: 404 / 405 / 501). */
export function isNotServed(e: unknown): boolean {
  return e instanceof ApiError && (e.status === 404 || e.status === 405 || e.status === 501);
}

/** Calm blankslate for endpoints the server does not serve yet. */
export function NotAvailable({ title = 'Not available yet', children }: { title?: string; children?: ReactNode }) {
  return (
    <Blankslate border narrow>
      <Blankslate.Visual>
        <ToolsIcon size="medium" />
      </Blankslate.Visual>
      <Blankslate.Heading as="h3">{title}</Blankslate.Heading>
      <Blankslate.Description>{children ?? 'This GitVault server does not provide this setting yet.'}</Blankslate.Description>
    </Blankslate>
  );
}

export type SettingsState<T> = AsyncState<T>;

/** `useAsync` for settings data; pair with `<SettingsAsync>`. */
export function useSettingsData<T>(load: () => Promise<T>, deps: DependencyList): AsyncState<T> {
  return useAsync(load, deps);
}

/** Like `<Async>`, but a not-served endpoint renders `<NotAvailable>` (or `notAvailable`). */
export function SettingsAsync<T>({
  state,
  label,
  notAvailable,
  children,
}: {
  state: AsyncState<T>;
  label?: string;
  notAvailable?: ReactNode;
  children: (data: T) => ReactNode;
}) {
  if (state.status === 'error' && isNotServed(state.error)) return <>{notAvailable ?? <NotAvailable />}</>;
  return (
    <Async state={state} label={label}>
      {children}
    </Async>
  );
}

/** Page for settings entries that have no implementation here (out of scope for this port). */
export function SettingsPlaceholder({ title }: { title: string }) {
  return (
    <>
      <Subhead>{title}</Subhead>
      <NotAvailable>These settings are not part of this GitVault build yet.</NotAvailable>
    </>
  );
}
