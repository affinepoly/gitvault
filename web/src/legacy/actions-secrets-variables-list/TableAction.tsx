/**
 * Ported from /work/frontend/packages/actions-secrets-variables-list/TableAction.tsx.
 * Changes: `operations` is passed to the dialog; `url` values are hash-route hrefs.
 */
import { Button, LinkButton } from '@primer/react';
import { useState } from 'react';
import { FormDialog } from './FormDialog';
import { testIdProps } from '../shims/test-id-props';

import { FormMode } from './types';
import type { TableActionProps } from './types';
import styles from './TableAction.module.css';

export const TableAction = ({ url, mode, message, useDialog, isEditableInScope, publicKey, keyId, tableDataUpdater, operations }: TableActionProps) => {
  const variant = isEditableInScope ? 'primary' : 'default';
  const [newItemDialogOpen, setNewItemDialogOpen] = useState(false);

  if (url) {
    if (useDialog) {
      // In this case, have a semantic <button> -- the URL represents where the dialog sends a verified fetch request
      // for auth reasons, not a literal page navigation
      return (
        <>
          <Button variant="default" className={styles.tableActionButton} onClick={() => setNewItemDialogOpen(true)} {...testIdProps('create-new-item-form-button')}>
            {message}
          </Button>
          {newItemDialogOpen && (
            <FormDialog
              mode={mode}
              onClose={() => setNewItemDialogOpen(false)}
              tableDataUpdater={tableDataUpdater}
              formMode={FormMode.add}
              url={url}
              publicKey={publicKey}
              keyId={keyId}
              rowId={''}
              operations={operations}
            />
          )}
        </>
      );
    } else {
      return (
        <LinkButton variant={variant} className={styles.tableActionButton} href={url}>
          {message}
        </LinkButton>
      );
    }
  } else {
    // Non-admins do not have a table action
    return <></>;
  }
};

export default TableAction;
