// Ported from /work/frontend/packages/platform-patterns/src/components/AlertPageSidebar/AlertMetadataContent.tsx.
// Changed: no error boundary wrapper (the app has none for sections).
import type { ReactNode } from 'react';

import styles from './AlertMetadataContent.module.css';

export const AlertMetadataContent = ({ children }: { children?: ReactNode }) => <div className={styles.AlertMetadataContent}>{children}</div>;
