/**
 * Ported from /work/frontend/packages/actions-secrets-variables-list/DeleteDialog.tsx.
 * Changes: the sudo prompt is dropped (token auth has no sudo mode); the verifiedFetch
 * `_method=delete` form post is replaced by `operations.remove(name)` (REST DELETE).
 */
import { useState } from 'react';
import { clsx } from 'clsx';
import { Dialog } from '@primer/react/experimental';
import { Button, Flash } from '@primer/react';
import type { DeleteDialogProps } from './types';
import styles from './DeleteDialog.module.css';

export const DeleteDialog = ({ url, rowId, name, mode, setClose, tableDataUpdater, operations }: DeleteDialogProps) => {
  const [err, setError] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [visible] = useState(true);

  return (
    <Dialog
      title={`Delete ${mode}`}
      onClose={() => {
        setClose(false, rowId);
        setError(false);
      }}
      className={clsx(!visible && styles.hidden)}
      renderFooter={() => {
        return (
          <Dialog.Footer>
            <Button
              variant="danger"
              block
              disabled={deleting}
              data-testid="confirm-delete-button"
              onClick={async () => {
                if (url && operations) {
                  // reset any previous errors
                  setError(false);
                  setDeleting(true);
                  let ok = true;
                  try {
                    await operations.remove(name ?? rowId);
                  } catch {
                    ok = false;
                  }
                  setDeleting(false);

                  if (ok) {
                    setClose(false, rowId);
                    tableDataUpdater(name ?? rowId);
                  } else {
                    setError(true);
                  }
                }
              }}
            >
              Yes, delete this {mode}
            </Button>
          </Dialog.Footer>
        );
      }}
      aria-label={`Delete ${mode}`}
      data-testid="delete-dialog"
    >
      {err && (
        <div className="mb-2">
          <Flash variant="danger">Unable to delete {mode}</Flash>
        </div>
      )}
      {deleting ? (
        <p>
          Deleting <code className="color-fg-default f6">{rowId}</code>...
        </p>
      ) : (
        <p>
          Are you sure you want to delete <code className="color-fg-default f6">{rowId}</code>?
        </p>
      )}
    </Dialog>
  );
};

export default DeleteDialog;
