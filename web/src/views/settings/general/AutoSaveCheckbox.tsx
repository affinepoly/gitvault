/**
 * `.form-checkbox.js-repo-option` with the `hx_status-indicator` of the legacy General settings
 * (edit_repositories/admin_screen/_features.html.erb, _merge_button.html.erb, _template.html.erb):
 * the form autosubmits on change and a spinner, then a green check or a red x, appears after the
 * label. Here the change is saved with a callback (a PATCH) instead of the Rails form.
 */
import { CheckIcon, XIcon } from '@primer/octicons-react';
import { Checkbox, Spinner } from '@primer/react';
import { useId, useState, type ReactNode } from 'react';

import { settingsStyles as s } from '../components';
import styles from './GeneralPage.module.css';

export type SaveStatus = 'idle' | 'saving' | 'ok' | 'error';

export function StatusIndicator({ status }: { status: SaveStatus }) {
  if (status === 'idle') return null;
  return (
    <span className={styles.statusIndicator} role="status" aria-live="polite">
      {status === 'saving' ? <Spinner size="small" srText="Saving" /> : null}
      {status === 'ok' ? <CheckIcon className="fgColor-success" aria-label="Saved" /> : null}
      {status === 'error' ? <XIcon className="fgColor-danger" aria-label="Not saved" /> : null}
    </span>
  );
}

export function AutoSaveCheckbox({
  label,
  note,
  checked,
  disabled,
  muted,
  onSave,
  children,
}: {
  label: ReactNode;
  note?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  muted?: boolean;
  /** Persist the new value; reject to show the red x and restore the box. */
  onSave: (value: boolean) => Promise<unknown>;
  /** Nested content shown under the note (sub options, callouts). */
  children?: ReactNode;
}) {
  const id = useId();
  const [value, setValue] = useState(checked);
  const [status, setStatus] = useState<SaveStatus>('idle');
  const change = (v: boolean) => {
    setValue(v);
    setStatus('saving');
    onSave(v).then(
      () => setStatus('ok'),
      () => {
        setValue(!v);
        setStatus('error');
      },
    );
  };
  return (
    <div className={s.formCheckbox}>
      <Checkbox id={id} checked={value} disabled={disabled} onChange={(e) => change(e.currentTarget.checked)} aria-describedby={note ? `${id}-desc` : undefined} />
      <label htmlFor={id} className={muted ? 'fgColor-muted' : undefined}>
        {label}
      </label>
      <StatusIndicator status={status} />
      {note ? (
        <p id={`${id}-desc`} className={s.note}>
          {note}
        </p>
      ) : null}
      {children}
    </div>
  );
}
