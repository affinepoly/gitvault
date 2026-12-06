// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageHeader/AlertPageHeader.tsx.
// Changed: the crumb links with react-router (hash routing) instead of a full page href.
import { Breadcrumbs, Heading, Stack } from '@primer/react';
import { Link as RouterLink } from 'react-router-dom';

import { AlertPageHeaderDetails } from './AlertPageHeaderDetails';
import type { AlertPageHeaderProps } from './types';

export const AlertPageHeader = ({ title, alertNumber, backButtonText, backButtonUrl, buttonGroup, ...detailsProps }: AlertPageHeaderProps) => (
  <Stack gap="condensed">
    {backButtonText && <CrumbTrail label={backButtonText} href={backButtonUrl} />}

    <Stack direction={{ narrow: 'vertical', regular: 'horizontal' }} gap={{ narrow: 'tight', regular: 'spacious' }} justify="space-between">
      <Heading as="h1" className="h2 text-normal text-wrap-balance">
        <span>{title}</span> {alertNumber !== undefined && <span className="fgColor-muted">#{alertNumber}</span>}
      </Heading>

      {buttonGroup ? (
        <Stack direction="horizontal" gap="condensed">
          {buttonGroup}
        </Stack>
      ) : null}
    </Stack>

    <AlertPageHeaderDetails {...detailsProps} />
  </Stack>
);

type CrumbTrailProps = {
  label: string;
  href?: string;
};

const CrumbTrail = ({ label, href }: CrumbTrailProps) => (
  <Breadcrumbs>
    {href ? (
      <Breadcrumbs.Item as={RouterLink} to={href}>
        <span>←</span> <span>{label}</span>
      </Breadcrumbs.Item>
    ) : (
      <Breadcrumbs.Item as="span" selected>
        {label}
      </Breadcrumbs.Item>
    )}
  </Breadcrumbs>
);
