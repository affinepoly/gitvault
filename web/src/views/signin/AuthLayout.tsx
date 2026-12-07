/**
 * Frame of the legacy sign-in pages (Sessions::AuthenticationWrapperComponent): logo or icon,
 * heading, optional description and flash, the muted form box, and anything after it (callout,
 * secondary links).
 */
import { Flash } from '@primer/react';
import { clsx } from 'clsx';
import { useEffect, type ReactNode } from 'react';
import { useLocation } from 'react-router-dom';

import { GitVaultMark } from '../../shell/GitVaultMark';
import styles from './Auth.module.css';

export interface AuthNotice {
  variant: 'danger' | 'success' | 'warning' | 'default';
  text: string;
}

/** A notice handed over in the router state (`navigate('/login', { state: { notice } })`). */
export function useRouteNotice(): AuthNotice | null {
  const { state } = useLocation() as { state: unknown };
  const n = state && typeof state === 'object' ? (state as { notice?: unknown }).notice : null;
  if (n && typeof n === 'object' && typeof (n as AuthNotice).text === 'string') return n as AuthNotice;
  return null;
}

export function AuthLayout({
  title,
  description,
  icon,
  notice,
  wide,
  after,
  children,
}: {
  title: ReactNode;
  description?: ReactNode;
  /** Replaces the logo (the two-factor pages show the device icon). */
  icon?: ReactNode;
  notice?: AuthNotice | null;
  wide?: boolean;
  after?: ReactNode;
  children: ReactNode;
}) {
  useEffect(() => {
    if (typeof title === 'string') document.title = `${title} · GitVault`;
  }, [title]);
  return (
    <div className={clsx(styles.Page, wide && styles.Wide)}>
      {icon ? (
        <div className={styles.Icon}>{icon}</div>
      ) : (
        <div className={styles.Logo}>
          <GitVaultMark size={48} />
        </div>
      )}
      <h1 className={styles.Heading}>{title}</h1>
      {description ? <p className={styles.Description}>{description}</p> : null}
      {notice ? (
        <Flash variant={notice.variant} className="mb-3" role={notice.variant === 'danger' ? 'alert' : 'status'}>
          {notice.text.split('\n').map((line, i) => (
            <span key={i}>
              {i > 0 ? <br /> : null}
              {line}
            </span>
          ))}
        </Flash>
      ) : null}
      <div className={styles.Box}>{children}</div>
      {after}
    </div>
  );
}

export { styles as authStyles };
