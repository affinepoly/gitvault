/**
 * The legacy confirmation dialog used across the webhook, deploy key and autolink settings
 * (Primer::Alpha::Dialog / `shared/details_dialog`): a title, an optional full-width warning
 * banner flush with the dialog edges, a body, and one full-width (block) confirm button in the
 * footer. Errors from the confirm action are shown in the dialog.
 */
import { Button, Dialog, Flash } from '@primer/react';
import { useState, type ReactNode } from 'react';

import { ErrorBox } from '../../../components/common';

export function ConfirmDialog({
  title,
  banner,
  bannerVariant = 'warning',
  children,
  confirmLabel,
  danger = true,
  onConfirm,
  onClose,
}: {
  title: string;
  banner?: ReactNode;
  bannerVariant?: 'warning' | 'danger';
  children?: ReactNode;
  confirmLabel: string;
  danger?: boolean;
  onConfirm: () => Promise<unknown> | void;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const confirm = async () => {
    setBusy(true);
    setError(null);
    try {
      await onConfirm();
    } catch (e) {
      setError(e);
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={title}
      onClose={onClose}
      width="medium"
      renderFooter={() => (
        <div className="p-3 border-top">
          <Button block variant={danger ? 'danger' : 'default'} onClick={() => void confirm()} disabled={busy}>
            {confirmLabel}
          </Button>
        </div>
      )}
    >
      {banner ? (
        <Flash full variant={bannerVariant} style={{ margin: `calc(var(--base-size-16) * -1) calc(var(--base-size-16) * -1) ${children || error ? 'var(--base-size-16)' : 'calc(var(--base-size-16) * -1)'}` }}>
          {banner}
        </Flash>
      ) : null}
      {children}
      {error ? (
        <div className="mt-3">
          <ErrorBox error={error} />
        </div>
      ) : null}
    </Dialog>
  );
}
