// Ported from /work/frontend/packages/secret-scanning-alerts/components/show/ShowHeader.tsx (with
// components/shared/AlertDismissalModal.tsx). Changed: close (resolve) and reopen call
// `PATCH .../secret-scanning/alerts/{n}` through view callbacks; custom patterns, closure requests and the
// Copilot survey are dropped (no endpoints / out of scope).
import { Banner, Button, Stack } from '@primer/react';
import { useState } from 'react';

import { AlertPageHeader } from '../platform-patterns/AlertPageHeader/AlertPageHeader';
import { DismissAlertModal } from '../platform-patterns/DismissAlertModal/DismissAlertModal';
import { COMMENT_MAX_LENGTH, DISMISSAL_REASONS } from './helper';
import { type Alert, ResolutionType } from './types';

const asError = (e: unknown) => (e instanceof Error ? e : new Error(String(e)));

export function ShowHeader({
  alert,
  backButtonUrl,
  onClose,
  onReopen,
}: {
  alert: Alert;
  backButtonUrl: string;
  onClose?: (resolution: string, comment: string) => Promise<void>;
  onReopen?: () => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<Error | null>(null);
  const [reopenError, setReopenError] = useState<Error | null>(null);

  const handleClose = (resolution: string, comment: string) => {
    if (!onClose) return;
    setPending(true);
    setError(null);
    onClose(resolution, comment).then(
      () => {
        setPending(false);
        setOpen(false);
      },
      (e: unknown) => {
        setPending(false);
        setError(asError(e));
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
        setReopenError(asError(e));
      },
    );
  };

  return (
    <Stack gap="normal">
      {reopenError && <Banner variant="critical" title="Error" hideTitle description={reopenError.message} onDismiss={() => setReopenError(null)} />}
      <AlertPageHeader
        title={alert.label}
        subtitle={
          <>
            <span className="text-bold">GitVault</span> detected a <span>secret</span>
          </>
        }
        alertNumber={alert.number}
        timestamp={new Date(alert.created_at)}
        status={getAlertHeaderStatus(alert)}
        backButtonText="Secret scanning alerts"
        backButtonUrl={backButtonUrl}
        buttonGroup={
          !alert.is_closed && onClose ? (
            <>
              <Button
                onClick={() => {
                  setError(null);
                  setOpen(true);
                }}
              >
                Close as
              </Button>
              {open && (
                <DismissAlertModal
                  onClose={() => setOpen(false)}
                  onDismiss={handleClose}
                  dismissalReasons={DISMISSAL_REASONS}
                  title="Close alert"
                  reasonLabel="Select a reason to close this alert."
                  submitLabel="Close alert"
                  isPending={pending}
                  error={error}
                  commentLabel="Comment"
                  commentPlaceholder="Add a comment"
                  commentMaxLength={COMMENT_MAX_LENGTH}
                />
              )}
            </>
          ) : alert.is_closed && onReopen ? (
            <Button loading={pending} loadingAnnouncement="Reopening alert" onClick={handleReopen}>
              Reopen alert
            </Button>
          ) : undefined
        }
      />
    </Stack>
  );
}

function getAlertHeaderStatus({ is_closed, resolution }: Pick<Alert, 'is_closed' | 'resolution'>) {
  if (!is_closed) return 'open' as const;
  if (resolution === ResolutionType.Revoked) return 'fixed' as const;
  return 'dismissed' as const;
}
