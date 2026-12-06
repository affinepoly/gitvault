// Ported from /work/frontend/packages/secret-scanning-alerts/components/show/ShowLocations.tsx and
// locations/RepoBlobLocationComponent.tsx. Changed: only commit (repository blob) locations from
// `GET .../secret-scanning/alerts/{n}/locations`; the code snippet is never shown (it would reveal the
// secret, and the REST location has no redacted lines), so every location shows the preview-unavailable
// note. Commit messages and authors are not in the REST location; the short SHA links to the commit.
import { copyText } from '../../components/copy';
import { ChevronDownIcon, ChevronRightIcon, CopyIcon, KebabHorizontalIcon, LockIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Details, Heading, IconButton, Link, Stack, useDetails } from '@primer/react';
import { Link as RouterLink } from 'react-router-dom';

import type { SecretLocation } from '../../api/security';
import styles from './ShowLocations.module.css';
import blobStyles from './RepoBlobLocationComponent.module.css';

export function ShowLocations({ locations, blobPath, commitPath }: { locations: SecretLocation[]; blobPath: (sha: string, path: string) => string; commitPath: (sha: string) => string }) {
  return (
    <>
      <div data-testid="alert-locations" className={styles.Box}>
        <Heading as="h3" className={styles.Heading}>
          {headingText(locations.length)}
        </Heading>
      </div>
      <Stack gap="normal" className={styles.Box_2}>
        {locations.map((location, index) => (
          <RepoBlobLocation key={`${location.details.commit_sha}:${location.details.path}:${index}`} index={index} location={location} blobPath={blobPath} commitPath={commitPath} />
        ))}
      </Stack>
    </>
  );
}

function RepoBlobLocation({ location, index, blobPath, commitPath }: { location: SecretLocation; index: number; blobPath: (sha: string, path: string) => string; commitPath: (sha: string) => string }) {
  const { getDetailsProps, open } = useDetails({ closeOnOutsideClick: false, defaultOpen: index === 0 });
  const d = location.details;
  const blobUrl = blobPath(d.commit_sha, d.path);
  const ChevronIcon = open ? ChevronDownIcon : ChevronRightIcon;
  return (
    <div data-testid={'repo-blob-location-container'} className={blobStyles.Box}>
      <Details {...getDetailsProps()}>
        <summary data-testid={'toggle-location'} className="d-flex flex-items-center p-1 rounded-2 bgColor-muted">
          <ChevronIcon aria-label={open ? 'Collapse location' : 'Expand location'} className="ml-2 fgColor-muted" />
          <Link as={RouterLink} data-testid={'blob-location-link'} to={blobUrl} className={blobStyles.Link}>
            {d.path}
          </Link>
          <span className="ml-1 text-small fgColor-muted">
            :{d.start_line}
            {d.end_line !== d.start_line ? `-${d.end_line}` : ''}
          </span>
          <IconButton
            className="ml-1"
            icon={CopyIcon}
            variant="invisible"
            size="small"
            aria-label="Copy path"
            onClick={(e) => {
              e.preventDefault();
              void copyText(d.path);
            }}
          />
          <ActionMenu>
            <ActionMenu.Anchor>
              <IconButton icon={KebabHorizontalIcon} variant="invisible" aria-label="Show file options" data-testid={'repo-blob-action-menu'} className={blobStyles.IconButton} />
            </ActionMenu.Anchor>
            <ActionMenu.Overlay>
              <ActionList>
                <ActionList.LinkItem href={`${blobUrl}`}>{'View file'}</ActionList.LinkItem>
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </summary>

        <div style={{ gap: 'var(--base-size-8)' }} className="d-flex flex-items-center p-3 fgColor-muted text-small">
          <LockIcon />
          <span>Code preview is hidden so the secret is not shown. Open the file to see it.</span>
        </div>

        <div className={blobStyles.Box_1}>
          <span className={blobStyles.Text_1}>Commit</span>
          <Link as={RouterLink} to={commitPath(d.commit_sha)} data-testid={'commit-link'} className={blobStyles.Link_1}>
            <span className={blobStyles.Text_3}>{d.commit_sha.substring(0, 7)}</span>
          </Link>
        </div>
      </Details>
    </div>
  );
}

function headingText(locationsCount: number): string {
  if (locationsCount === 1) {
    return 'Detected in 1 location';
  }
  return `Detected in ${locationsCount} locations`;
}
