/*
 * Ported from the legacy frontend: packages/global-navigation/primitives/NavItemLink.tsx and ItemDivider.tsx.
 * Changed: analytics and UI-command keybindings dropped; links use react-router.
 */
import type { IconProps } from '@primer/octicons-react';
import { Button, type ButtonProps, IconButton } from '@primer/react';
import { clsx } from 'clsx';
import type React from 'react';
import { Link } from 'react-router-dom';

import styles from './styles.module.css';

export interface NavLinkItemProps {
  id?: string;
  /** Router path (without `#`). Without it a button is rendered. */
  href?: string;
  linkText?: React.ReactNode;
  'aria-label': string;
  icon: React.ComponentType<IconProps>;
  className?: string;
  onClick?: ButtonProps['onClick'];
  onMouseEnter?: ButtonProps['onMouseEnter'];
  onFocus?: ButtonProps['onFocus'];
  'aria-haspopup'?: ButtonProps['aria-haspopup'];
  'aria-expanded'?: boolean;
  ref?: React.Ref<HTMLButtonElement>;
}

/** An icon (or icon + text) item in the TopNav. */
export function NavLinkItem({ href, linkText, icon: Icon, className, ...props }: NavLinkItemProps) {
  if (!href) return <NavButtonItem linkText={linkText} icon={Icon} className={className} {...props} />;
  const { ref: _ref, ...rest } = props;
  return linkText ? (
    <Button as={Link} to={href} variant="invisible" className={clsx(styles.appHeaderButton, className)} leadingVisual={Icon} {...rest}>
      {linkText}
    </Button>
  ) : (
    <IconButton as={Link} to={href} variant="invisible" icon={Icon} className={clsx(styles.appHeaderButton, className)} {...rest} />
  );
}

export function NavButtonItem({ linkText, icon: Icon, className, ...props }: Omit<NavLinkItemProps, 'href'>) {
  return linkText ? (
    <Button variant="invisible" className={clsx(styles.appHeaderButton, className)} leadingVisual={Icon} {...props}>
      {linkText}
    </Button>
  ) : (
    <IconButton variant="invisible" icon={Icon} className={clsx(styles.appHeaderButton, className)} {...props} />
  );
}

export function ItemDivider() {
  return <div className={clsx(styles.itemDivider, 'hide-sm hide-md')} />;
}
