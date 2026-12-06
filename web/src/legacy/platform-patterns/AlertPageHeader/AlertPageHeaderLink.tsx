// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageHeader/AlertPageHeaderLink.tsx.
// Changed: in-app paths go through react-router.
import { Link } from '@primer/react';
import type { ReactNode } from 'react';
import { Link as RouterLink } from 'react-router-dom';

export const AlertPageHeaderLink = ({ href, children }: { href: string; children: ReactNode }) => (
  <Link as={RouterLink} inline muted to={href}>
    {children}
  </Link>
);
