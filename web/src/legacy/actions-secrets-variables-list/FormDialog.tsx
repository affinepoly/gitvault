/**
 * Ported from /work/frontend/packages/actions-secrets-variables-list/FormDialog.tsx.
 * Changes: the sudo prompt (`@gitvault-ui/sudo`) is dropped (token auth has no sudo mode); the
 * verifiedFetch form post is replaced by `operations.save` (REST PUT/POST/PATCH; secrets are
 * sealed with the public key inside it); the error message comes from the API error; variable
 * values are kept as plain text (the REST API does not base64 them like the Rails payload did);
 * Flash is kept as in legacy.
 */
import type { FormEvent } from 'react';
import { useState } from 'react';
import { Dialog } from '@primer/react/experimental';
import { Flash, FormControl, Textarea, TextInput } from '@primer/react';
import { clsx } from 'clsx';
import { ItemsScope, ListMode, FormMode, type Item, type FormDialogProps } from './types';
import { testIdProps } from '../shims/test-id-props';
import { capitalize } from './util';

import styles from './FormDialog.module.css';

export const FormDialog = ({ mode, name, value, onClose, tableDataUpdater, formMode, keyId, url, operations }: FormDialogProps) => {
  const [err, setError] = useState(false);
  const [errorMessage, setErrorMessage] = useState('');

  const [nameValue, setNameValue] = useState<string>(name || '');
  const [itemValue, setItemValue] = useState<string>(value || '');

  const prefix = capitalize(formMode);

  const [visible, setVisible] = useState(true);
  const [saving, setSaving] = useState(false);

  const resetToDefaultStates = () => {
    setError(false);
    setErrorMessage('');
    setSaving(false);
  };

  const handleSubmit = async (_e: FormEvent<HTMLElement> | React.MouseEvent<HTMLElement>) => {
    resetToDefaultStates();
    if (!nameValue || !itemValue || (!keyId && mode === ListMode.secret)) {
      setError(true);
      setErrorMessage('Name and value are required');
      return;
    }

    if (url && operations) {
      setSaving(true);
      try {
        await operations.save({ name: nameValue, value: itemValue, formMode, originalName: name });
      } catch (e) {
        setSaving(false);
        setErrorMessage(e instanceof Error && e.message ? e.message : `An error occurred while saving your ${mode}, please try again`);
        setError(true);
        return;
      }
      setSaving(false);
      onClose();

      const result: Item = {
        name: nameValue.toUpperCase(),
        value: mode === ListMode.secret ? undefined : itemValue,
        scope: ItemsScope.Environment,
        updated_at: new Date(Date.now()),
      };

      // Generate new URL for update/delete routes
      const urlArray = url.split('/');
      urlArray.pop();
      urlArray.push(nameValue.toUpperCase());
      const newUrl = urlArray.join('/');

      tableDataUpdater(result, newUrl, formMode);
      setVisible(false);
    }
  };

  return (
    <Dialog
      title={`${prefix} ${mode}`}
      className={clsx(!visible && styles.hidden)}
      onClose={() => {
        resetToDefaultStates();
        onClose();
      }}
      footerButtons={[
        {
          buttonType: 'danger',
          content: 'Cancel',
          onClick: () => {
            resetToDefaultStates();
            onClose();
          },
        },
        {
          buttonType: 'primary',
          content: `${prefix} ${mode}`,
          onClick: (e) => {
            void handleSubmit(e);
          },
          autoFocus: true,
          disabled: saving,
          ...testIdProps('submit-button'),
        },
      ]}
    >
      <Dialog.Body data-testid="form-dialog">
        {err && (
          <div className="mb-2">
            <Flash variant="danger" data-testid="error-block">
              {errorMessage}
            </Flash>
          </div>
        )}
        {mode === ListMode.secret && formMode === FormMode.update ? (
          <p>
            <code className="color-fg-default f4" data-testid={`environment-${mode}-name`}>
              {nameValue}
            </code>
          </p>
        ) : (
          <FormControl>
            <FormControl.Label>Name</FormControl.Label>
            <TextInput
              className={styles.Input}
              placeholder={`YOUR_${mode.toUpperCase()}_NAME`}
              value={nameValue}
              onChange={(e) => setNameValue(e.target.value)}
              data-testid={`environment-${mode}-name-input`}
            />
          </FormControl>
        )}
        <FormControl>
          <FormControl.Label>
            <div className="mt-2">Value</div>
          </FormControl.Label>
          <Textarea
            placeholder={`${capitalize(mode)} value`}
            value={itemValue}
            onChange={(e) => setItemValue(e.target.value)}
            block
            data-testid={`environment-${mode}-value`}
          />
        </FormControl>
      </Dialog.Body>
    </Dialog>
  );
};

export default FormDialog;
