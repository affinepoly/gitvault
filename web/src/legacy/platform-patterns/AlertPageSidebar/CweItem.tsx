// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageSidebar/CweItem.tsx.
// Changed: the legacy body is an HTML fragment fetched from `/cwe/{id}`; we have no such endpoint and never
// inject server HTML, so the details show the CWE name from the API (when known) and a link to the CWE entry.
import { Link } from '@primer/react';
import { memo } from 'react';

import { AlertMetadataDetails } from './AlertMetadataDetails';

type CweItemProps = {
  number: number;
  name?: string;
};

export const CweItem = memo(({ number, name }: CweItemProps) => (
  <AlertMetadataDetails
    summary={
      <>
        <span className="sr-only">Weakness</span> {`CWE-${number}`}
      </>
    }
  >
    {name ? <span className="fgColor-default">{name}</span> : null}
    <Link href={`https://cwe.mitre.org/data/definitions/${number}.html`} target="_blank" rel="noopener noreferrer" inline>
      Learn more about CWE-{number}
    </Link>
  </AlertMetadataDetails>
));

CweItem.displayName = 'CweItem';
