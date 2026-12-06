/** Ported unchanged from /work/frontend/packages/actions-secrets-variables-list/DescriptionElement.tsx. */
import type { DescriptionElementProps } from './types';
import { Link } from '@primer/react';
import styles from './DescriptionElement.module.css';

export const DescriptionElement = ({ description }: DescriptionElementProps) => {
  return (
    <div className="mt-2">
      <span className={styles.descriptionText}>
        {description.text}
        <Link href={description.contextUrl} inline>
          {description.contextLinkText}
        </Link>
        .
      </span>
    </div>
  );
};

export default DescriptionElement;
