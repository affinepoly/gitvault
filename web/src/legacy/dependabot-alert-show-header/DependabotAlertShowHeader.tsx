// Ported from /work/frontend/packages/dependabot-alert-show-header/DependabotAlertShowHeader.tsx and
// DismissAlertButton.tsx. Changed: Rails chose one `alertAction` per viewer; here the actions are
// "dismiss" for open alerts and "reopen" for dismissed ones, both through `PATCH .../dependabot/alerts/{n}`
// (callbacks from the view). Delegated dismissal requests are not available (no endpoint). On success the
// view reloads the alert instead of reloading the page.
import { Banner, Button, Stack } from '@primer/react';
import { useRef, useState } from 'react';

import { announce } from '../shims/aria-live';
import { AlertPageHeader } from '../platform-patterns/AlertPageHeader/AlertPageHeader';
import { AlertPageHeaderLink } from '../platform-patterns/AlertPageHeader/AlertPageHeaderLink';
import type { AlertStatus } from '../platform-patterns/AlertPageHeader/types';
import { DismissAlertModal } from '../platform-patterns/DismissAlertModal/DismissAlertModal';
import { DIRECT_DISMISSAL_COMMENT_MAX_LENGTH, DISMISS_COPY, DISMISSAL_REASONS } from './consts';
import styles from './DependabotAlertShowHeader.module.css';
import { TrailingMessage, type TrailingMessageProps } from './TrailingMessage';

const STATUS_MAP: Record<string, AlertStatus> = {
  open: 'open',
  fixed: 'fixed',
  dismissed: 'dismissed',
};

export type DependabotAlertShowHeaderProps = {
  alertTitle: string;
  alertNumber: number;
  alertOpenedAt: string;
  backButtonPath: string;
  backButtonText?: string;
  packageName: string;
  ecosystem: string;
  manifestPath: string;
  manifestBlobPath: string;
  state: string;
  /** Dismiss (open alerts) via PATCH; omitted when the viewer cannot manage alerts. */
  onDismiss?: (reason: string, comment: string) => Promise<void>;
  /** Reopen (dismissed alerts) via PATCH. */
  onReopen?: () => Promise<void>;
} & TrailingMessageProps;

const asError = (e: unknown) => (e instanceof Error ? e : new Error(String(e)));

export const DependabotAlertShowHeader = ({
  alertTitle,
  alertNumber,
  alertOpenedAt,
  backButtonPath,
  backButtonText = 'Dependabot alerts',
  packageName,
  ecosystem,
  manifestPath,
  manifestBlobPath,
  state,
  onDismiss,
  onReopen,
  ...trailingMessageProps
}: DependabotAlertShowHeaderProps) => {
  const [dialogOpen, setDialogOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [dismissError, setDismissError] = useState<Error | null>(null);
  const [actionError, setActionError] = useState<Error | null>(null);
  const actionButtonRef = useRef<HTMLButtonElement>(null);

  const handleDismiss = (reason: string, comment: string) => {
    if (!onDismiss) return;
    setPending(true);
    setDismissError(null);
    onDismiss(reason, comment).then(
      () => {
        setPending(false);
        setDialogOpen(false);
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
    setActionError(null);
    onReopen().then(
      () => setPending(false),
      (e: unknown) => {
        setPending(false);
        const err = asError(e);
        setActionError(err);
        announce(err.message, { assertive: true });
      },
    );
  };

  const renderAlertAction = () => {
    if (state === 'open' && onDismiss)
      return (
        <>
          <Button
            type="button"
            onClick={() => {
              setDismissError(null);
              setDialogOpen(true);
            }}
          >
            Dismiss alert
          </Button>
          {dialogOpen && (
            <DismissAlertModal
              onClose={() => setDialogOpen(false)}
              onDismiss={handleDismiss}
              dismissalReasons={DISMISSAL_REASONS}
              title={DISMISS_COPY.title}
              reasonLabel={DISMISS_COPY.reasonLabel}
              submitLabel={DISMISS_COPY.submitLabel}
              isPending={pending}
              error={dismissError}
              commentMaxLength={DIRECT_DISMISSAL_COMMENT_MAX_LENGTH}
            />
          )}
        </>
      );
    if (state === 'dismissed' && onReopen)
      return (
        <Button ref={actionButtonRef} type="button" loading={pending} loadingAnnouncement="Reopening alert" onClick={handleReopen}>
          Reopen alert
        </Button>
      );
    return undefined;
  };

  return (
    <Stack gap="normal">
      {actionError && (
        <Banner
          variant="critical"
          title="Error"
          hideTitle
          description={actionError.message}
          onDismiss={() => {
            setActionError(null);
            actionButtonRef.current?.focus();
          }}
          className={styles.ErrorBanner}
        />
      )}
      <AlertPageHeader
        title={alertTitle}
        alertNumber={alertNumber}
        status={STATUS_MAP[state] ?? 'dismissed'}
        subtitle={
          <>
            On <span className="text-bold">{packageName}</span> ({ecosystem}) <AlertPageHeaderLink href={manifestBlobPath}>{manifestPath}</AlertPageHeaderLink>
          </>
        }
        trailingMessage={hasTrailingMessage(trailingMessageProps) ? <TrailingMessage {...trailingMessageProps} /> : null}
        backButtonText={backButtonText}
        backButtonUrl={backButtonPath}
        timestamp={new Date(alertOpenedAt)}
        buttonGroup={renderAlertAction()}
      />
    </Stack>
  );
};

const hasTrailingMessage = ({ showDismissMetadata, showAutoDismissMetadata, showFixedMetadata }: TrailingMessageProps) => showDismissMetadata || showAutoDismissMetadata || showFixedMetadata;
