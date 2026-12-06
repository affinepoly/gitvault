/*
 * Ported from the legacy frontend: packages/global-navigation/user-menu/GlobalNavUserMenu.tsx,
 * GlobalNavUserMenuToggle.tsx and GlobalNavUserMenu.module.css (unchanged).
 * Kept: the anchored overlay (fullscreen when narrow), the header with avatar, login and name,
 * the ActionList groups. Changed: items come from `userMenuGroups` (nav-items.ts); user status,
 * account switcher, staff tools, feature previews, Copilot and enterprise items are dropped;
 * an Appearance group switches the colour mode (the legacy settings page is not ported).
 */
import { CheckIcon, DeviceDesktopIcon, MoonIcon, SignOutIcon, SunIcon } from '@primer/octicons-react';
import { ActionList, AnchoredOverlay, IconButton, Truncate } from '@primer/react';
import { useRef, useState } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import { setColorMode, useColorMode, type Mode } from '../../../app/theme';
import { UserAvatar } from '../../UserAvatar';
import { userMenuGroups, withLogin } from '../../nav-items';
import styles from './GlobalNavUserMenu.module.css';

export interface UserMenuOwner {
  login?: string;
  name?: string | null;
  avatarUrl?: string;
}

const MODES: [Mode, string, typeof SunIcon][] = [
  ['auto', 'Sync with system', DeviceDesktopIcon],
  ['light', 'Light', SunIcon],
  ['dark', 'Dark', MoonIcon],
];

export function GlobalNavUserMenu({ owner, onSignOut }: { owner: UserMenuOwner; onSignOut: () => void }) {
  const [open, setOpen] = useState(false);
  const anchorRef = useRef<HTMLButtonElement>(null);
  const mode = useColorMode();
  const navigate = useNavigate();
  const label = `${open ? 'Close' : 'Open'} user navigation menu`;
  const close = () => {
    setOpen(false);
    setTimeout(() => anchorRef.current?.focus());
  };

  return (
    <div className={styles.container}>
      <IconButton
        ref={anchorRef}
        className={styles.anchor}
        variant="invisible"
        icon={() => <UserAvatar login={owner.login} src={owner.avatarUrl} size={32} />}
        aria-label={label}
        aria-haspopup="menu"
        onClick={() => setOpen(!open)}
        data-login={owner.login}
      />
      <AnchoredOverlay
        open={open}
        onClose={close}
        renderAnchor={null}
        anchorRef={anchorRef}
        width="small"
        side="outside-bottom"
        align="end"
        variant={{ narrow: 'fullscreen', regular: 'anchored' }}
        overlayProps={{ role: 'dialog', 'aria-labelledby': 'global-nav-user-menu-header', overflow: 'auto', maxHeight: 'fit-content' }}
      >
        <div className="d-flex px-3 pt-3" aria-label={owner.login ?? 'Signed in'} role="heading" aria-level={1}>
          <span className="sr-only" id="global-nav-user-menu-header">User navigation</span>
          <div className="d-flex flex-1">
            <UserAvatar login={owner.login} src={owner.avatarUrl} size={32} />
            <div className="lh-condensed overflow-hidden d-flex flex-column flex-justify-center ml-2 f5 mr-auto">
              <div className="text-bold">
                <Truncate title={owner.login ?? 'Signed in'} maxWidth={160}>{owner.login ?? 'Signed in'}</Truncate>
              </div>
              <div className="fgColor-muted">
                <Truncate title={owner.name ?? ''} maxWidth={160}>{owner.login ? (owner.name ?? '') : 'Profile not available yet'}</Truncate>
              </div>
            </div>
          </div>
        </div>
        <div className="p-2">
          <ActionList variant="full">
            {userMenuGroups.map((group, i) => (
              <ActionListGroup key={i} divider={i > 0}>
                {group.map((item) => {
                  const Icon = item.icon;
                  const needsLogin = item.href.includes('{login}');
                  return (
                    <ActionList.LinkItem
                      key={item.key}
                      as={Link}
                      to={withLogin(item.href, owner.login)}
                      onClick={close}
                      inactiveText={needsLogin && !owner.login ? 'Needs the /user endpoint' : undefined}
                    >
                      <ActionList.LeadingVisual>
                        <Icon />
                      </ActionList.LeadingVisual>
                      {item.label}
                    </ActionList.LinkItem>
                  );
                })}
              </ActionListGroup>
            ))}
            <ActionList.Divider />
            <ActionList.Group>
              {/* A plain list (not an ActionMenu): Primer requires a heading level here. */}
              <ActionList.GroupHeading as="h3">Appearance</ActionList.GroupHeading>
              {MODES.map(([m, text, Icon]) => (
                <ActionList.Item key={m} role="menuitemradio" aria-checked={mode === m} onSelect={() => setColorMode(m)}>
                  <ActionList.LeadingVisual>
                    <Icon />
                  </ActionList.LeadingVisual>
                  {text}
                  {mode === m ? (
                    <ActionList.TrailingVisual>
                      <CheckIcon />
                    </ActionList.TrailingVisual>
                  ) : null}
                </ActionList.Item>
              ))}
            </ActionList.Group>
            <ActionList.Divider />
            <ActionList.Item
              onSelect={() => {
                setOpen(false);
                onSignOut();
                void navigate('/login');
              }}
            >
              <ActionList.LeadingVisual>
                <SignOutIcon />
              </ActionList.LeadingVisual>
              Sign out
            </ActionList.Item>
          </ActionList>
        </div>
      </AnchoredOverlay>
    </div>
  );
}

function ActionListGroup({ divider, children }: { divider: boolean; children: React.ReactNode }) {
  return (
    <>
      {divider ? <ActionList.Divider /> : null}
      {children}
    </>
  );
}

