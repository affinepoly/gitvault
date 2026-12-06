// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageSidebar/AlertMetadataHeader.tsx.
// Changed: only the `info` variant and the plain header (the gear edit button needs assignee editing, no backend).
import { InfoIcon } from '@primer/octicons-react';
import { AnchoredOverlay, Button, Heading } from '@primer/react';
import { clsx } from 'clsx';
import { useState, type ReactNode } from 'react';

import { testIdProps } from '../../shims/test-id-props';
import styles from './AlertMetadataHeader.module.css';

export type AlertMetadataHeaderProps = {
  title: string;
  headingTag?: 'h2' | 'h3' | 'h4';
  testId?: string;
  variant?: 'info';
  infoContent?: ReactNode;
};

function InfoButton({ title, infoContent }: { title: string; infoContent: ReactNode }) {
  const [open, setOpen] = useState(false);

  return (
    <AnchoredOverlay
      open={open}
      onOpen={() => setOpen(true)}
      onClose={() => setOpen(false)}
      align="end"
      side="outside-top"
      overlayProps={{ maxWidth: 'medium' }}
      renderAnchor={(anchorProps) => (
        <Button {...anchorProps} block variant="invisible" trailingAction={InfoIcon}>
          <span className="sr-only">About {title}</span>
        </Button>
      )}
    >
      {infoContent}
    </AnchoredOverlay>
  );
}

export const AlertMetadataHeader = ({ headingTag = 'h3', title, testId, variant, infoContent }: AlertMetadataHeaderProps) => (
  <div className={styles.AlertMetadataHeader} {...(testId ? testIdProps(testId) : {})}>
    <Heading as={headingTag} className={clsx(styles.AlertMetadataHeading, 'f6 color-fg-muted')}>
      {title}
    </Heading>

    {variant === 'info' ? <InfoButton title={title} infoContent={infoContent} /> : null}
  </div>
);
