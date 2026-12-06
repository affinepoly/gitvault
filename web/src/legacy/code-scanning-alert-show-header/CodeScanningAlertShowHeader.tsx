// Ported from /work/frontend/packages/code-scanning-alert-show-header/CodeScanningAlertShowHeader.tsx and
// DismissAlertButton.tsx. Changed: dismiss and reopen call `PATCH .../code-scanning/alerts/{n}` through
// callbacks from the view (which reloads the alert instead of the page); tracking issues and delegated
// dismissal requests are dropped (no endpoints).
import { Banner, Button, Stack } from '@primer/react';
import { useRef, useState } from 'react';

import { announce } from '../shims/aria-live';
import { AlertPageHeader } from '../platform-patterns/AlertPageHeader/AlertPageHeader';
import type { AlertStatus } from '../platform-patterns/AlertPageHeader/types';
import { DismissAlertModal } from '../platform-patterns/DismissAlertModal/DismissAlertModal';
import styles from './CodeScanningAlertShowHeader.module.css';
import { COMMENT_MAX_LENGTH, DISMISS_COPY, DISMISSAL_REASONS } from './consts';

const STATUS_MAP: Partial<Record<string, AlertStatus>> = {
  open: 'open',
  fixed: 'fixed',
  dismissed: 'dismissed',
  in_pr: 'open',
  in_branch: 'open',
  unknown: 'open',
};

const STATUS_LABEL_MAP: Partial<Record<string, string>> = {
  in_pr: 'In pull request',
  in_branch: 'On branch',
};

export type CodeScanningAlertShowHeaderProps = {
  alertTitle: string;
  alertNumber: number;
  backButtonUrl: string;
  branchName: string | null;
  status: string;
  statusDate: string | null;
  onDismiss?: (reason: string, comment: string) => Promise<void>;
  onReopen?: () => Promise<void>;
};

const asError = (e: unknown) => (e instanceof Error ? e : new Error(String(e)));

export const CodeScanningAlertShowHeader = ({ alertTitle, alertNumber, backButtonUrl, status, statusDate, branchName, onDismiss, onReopen }: CodeScanningAlertShowHeaderProps) => {
  const [isOpen, setIsOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [dismissError, setDismissError] = useState<Error | null>(null);
  const [reopenError, setReopenError] = useState<Error | null>(null);
  const reopenButtonRef = useRef<HTMLButtonElement>(null);

  const label = STATUS_LABEL_MAP[status];
  const statusBadge = STATUS_MAP[status] ?? 'open';

  // Dismiss is available for every status except dismissed. Fixed alerts remain dismissable.
  const showDismissButton = Boolean(onDismiss) && status !== 'dismissed';
  // Reopen exclusively fills the action slot for dismissed alerts.
  const showReopenButton = Boolean(onReopen) && status === 'dismissed';

  const handleDismiss = (resolution: string, comment: string) => {
    if (!onDismiss) return;
    setPending(true);
    setDismissError(null);
    onDismiss(resolution, comment).then(
      () => {
        setPending(false);
        setIsOpen(false);
      },
      (e: unknown) => {
        setPending(false);
        setDismissError(asError(e));
      },
    );
  };

  const handleReopen = () => {
    if (!onReopen) return;
    setPending(true);
    setReopenError(null);
    onReopen().then(
      () => setPending(false),
      (e: unknown) => {
        setPending(false);
        const err = asError(e);
        setReopenError(err);
        announce(err.message, { assertive: true });
      },
    );
  };

  return (
    <Stack gap="normal">
      {showReopenButton && reopenError && (
        <Banner
          variant="critical"
          title="Error"
          hideTitle
          description={reopenError.message}
          onDismiss={() => {
            setReopenError(null);
            reopenButtonRef.current?.focus();
          }}
          className={styles.ErrorBanner}
        />
      )}
      <AlertPageHeader
        backButtonText="Code scanning alerts"
        backButtonUrl={backButtonUrl}
        title={alertTitle}
        alertNumber={alertNumber}
        status={statusBadge}
        subtitle={branchName || label ? <Subtitle branchName={branchName} label={label ?? 'On branch'} /> : undefined}
        timestamp={statusDate ? new Date(statusDate) : undefined}
        buttonGroup={
          showDismissButton ? (
            <>
              <Button
                type="button"
                onClick={() => {
                  setDismissError(null);
                  setIsOpen(true);
                }}
              >
                Dismiss alert
              </Button>
              {isOpen && (
                <DismissAlertModal
                  onClose={() => setIsOpen(false)}
                  onDismiss={handleDismiss}
                  dismissalReasons={DISMISSAL_REASONS}
                  title={DISMISS_COPY.title}
                  reasonLabel={DISMISS_COPY.reasonLabel}
                  submitLabel={DISMISS_COPY.submitLabel}
                  isPending={pending}
                  error={dismissError}
                  commentMaxLength={COMMENT_MAX_LENGTH}
                />
              )}
            </>
          ) : showReopenButton ? (
            <Button ref={reopenButtonRef} type="button" loading={pending} loadingAnnouncement="Reopening alert" onClick={handleReopen}>
              Reopen alert
            </Button>
          ) : undefined
        }
      />
    </Stack>
  );
};

const Subtitle = ({ branchName, label }: { branchName: string | null; label: string }) =>
  branchName ? (
    <>
      {label} <span className={styles.BranchName}>{branchName}</span>
    </>
  ) : (
    label
  );
