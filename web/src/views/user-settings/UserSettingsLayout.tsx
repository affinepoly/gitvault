/**
 * The personal settings frame (settings/_header + navigation/_settings): the account heading and
 * the settings NavList beside the page. Only the pages this server serves are listed ("Sessions"
 * and "Password and authentication"); signed out, the page asks to sign in.
 */
import { DeviceDesktopIcon, ShieldLockIcon } from '@primer/octicons-react';
import { NavList } from '@primer/react';
import { useEffect, type ReactNode } from 'react';
import { Link, Navigate, useLocation } from 'react-router-dom';

import { useApi } from '../../app/ApiContext';
import { loginPath } from '../../app/navigation';
import { UserAvatar } from '../../shell/UserAvatar';
import layout from '../settings/SettingsLayout.module.css';
import styles from './UserSettings.module.css';

const ITEMS = [
  { href: '/settings/security', match: ['/settings/security', '/settings/two_factor_authentication'], label: 'Password and authentication', icon: ShieldLockIcon },
  { href: '/settings/sessions', match: ['/settings/sessions'], label: 'Sessions', icon: DeviceDesktopIcon },
];

export function UserSettingsLayout({ title, children }: { title: string; children: ReactNode }) {
  const { signedIn, user, token } = useApi();
  const { pathname, search } = useLocation();
  useEffect(() => {
    document.title = `${title} · GitVault`;
  }, [title]);
  if (!signedIn) return <Navigate to={loginPath(`${pathname}${search}`)} replace />;
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 mt-4">
      <div className={styles.header}>
        <UserAvatar login={user?.login} src={user?.avatar_url} size={48} />
        <div>
          <h1 className={styles.title}>{user ? (user.name ?? user.login) : 'Your account'}</h1>
          <p className={styles.sub}>Your personal account</p>
        </div>
      </div>
      {token ? (
        <p className="fgColor-muted f6">These settings need a browser session: sign in with your password (token sign-in does not reach them).</p>
      ) : null}
      <div className={layout.layout}>
        <div className={layout.sidebar}>
          <NavList aria-label="Account settings">
            <NavList.Group title="Access">
              {ITEMS.map((it) => (
                <NavList.Item key={it.href} as={Link} to={it.href} aria-current={it.match.some((m) => pathname.startsWith(m)) ? 'page' : undefined}>
                  <NavList.LeadingVisual>
                    <it.icon />
                  </NavList.LeadingVisual>
                  {it.label}
                </NavList.Item>
              ))}
            </NavList.Group>
          </NavList>
        </div>
        <div className={layout.main}>{children}</div>
      </div>
    </div>
  );
}
