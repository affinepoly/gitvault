/**
 * Email notifications (push emails), from the server-rendered legacy pages
 * /work/decoded/app/views/edit_repositories/pages/notifications.html.erb (configured: one
 * `listgroup-item hook-item` with Active/Inactive, the addresses, Edit and the "Clear email
 * notification settings?" dialog) and edit_notifications.html.erb with
 * app/forms/edit_repositories/email_notifications_form.rb and email_notifications_config_form.rb
 * (Address, Approved header, Active, "Setup notifications" / "Update settings").
 *
 * Changes: legacy stores these as an `email` service hook through the Rails form; here they are
 * read and written at `/repos/{o}/{r}/notifications/email` (not served yet; mocked).
 */
import { CheckIcon, DotFillIcon } from '@primer/octicons-react';
import { Button, Checkbox, Dialog, Flash, FormControl, TextInput } from '@primer/react';
import { useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { clearEmailNotifications, emailAddressError, emailNotifications, updateEmailNotifications, type EmailNotificationSettings } from '../../../api/settings/repo';
import { ErrorBox } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { SettingsAsync, Subhead, useSettingsData } from '../components';
import { settingsPath, settingsPaths } from '../paths';
import styles from './NotificationsPage.module.css';

export function NotificationsPage({ edit = false }: { edit?: boolean }) {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const [version, setVersion] = useState(0);
  const state = useSettingsData(() => emailNotifications(api, loc), [api, loc, version]);
  const configured = state.status === 'ok' && state.data.addresses.length > 0;
  const showForm = edit || (state.status === 'ok' && !configured);
  return (
    <>
      <Subhead description="Setup email addresses to receive notifications when push events are triggered.">{showForm ? 'Email notifications' : 'Notifications'}</Subhead>
      <SettingsAsync state={state} label="Loading notification settings…">
        {(settings) => (showForm ? <EmailForm settings={settings} isNew={!configured} /> : <Configured settings={settings} onCleared={() => setVersion((v) => v + 1)} />)}
      </SettingsAsync>
    </>
  );
}

function Configured({ settings, onCleared }: { settings: EmailNotificationSettings; onCleared: () => void }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const editPath = settingsPath(loc, 'notifications/edit');
  return (
    <div className="col-12">
      <ul className={styles.listgroup}>
        <li className={styles.item}>
          <div className="gap-2 d-flex flex-items-center">
            <div className={styles.status}>
              <span>{settings.active ? 'Active' : 'Inactive'}</span>
              <span className="ml-1">{settings.active ? <CheckIcon className="fgColor-success" /> : <DotFillIcon className="fgColor-muted" />}</span>
            </div>
            <div className={`mx-2 ${styles.addresses}`}>
              <Link to={editPath}>{settings.addresses.join(' ')}</Link>
            </div>
            <div className="flex-1 d-flex flex-justify-end gap-1">
              <Button as={Link} to={editPath} size="small">
                Edit
              </Button>
              <Button variant="danger" size="small" onClick={() => setConfirm(true)}>
                Delete
              </Button>
            </div>
          </div>
        </li>
      </ul>
      {confirm ? (
        <Dialog
          title="Clear email notification settings?"
          onClose={() => setConfirm(false)}
          footerButtons={[
            {
              buttonType: 'danger',
              block: true,
              content: 'Yes, clear email notification settings',
              onClick: () => clearEmailNotifications(api, loc).then(onCleared, setError),
            },
          ]}
        >
          <Flash variant="warning" full>
            This action cannot be undone. Future events will no longer be delivered to your configured email addresses.
          </Flash>
          {error ? <ErrorBox error={error} /> : null}
        </Dialog>
      ) : null}
    </div>
  );
}

function EmailForm({ settings, isNew }: { settings: EmailNotificationSettings; isNew: boolean }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const [address, setAddress] = useState(settings.addresses.join(' '));
  const [secret, setSecret] = useState(settings.approved_header ?? '');
  const [active, setActive] = useState(isNew ? true : settings.active);
  const [submitted, setSubmitted] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const addressError = submitted ? emailAddressError(address) : null;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setSubmitted(true);
    if (emailAddressError(address)) return;
    setBusy(true);
    updateEmailNotifications(api, loc, { addresses: address.trim().split(/\s+/), approved_header: secret.trim() || null, active }).then(
      () => navigate(settingsPaths.notifications(loc)),
      (err: unknown) => (setError(err), setBusy(false)),
    );
  };

  return (
    <div className="col-md-9 col-12">
      <p className="fgColor-subtle">Asterisk (*) denotes a required field</p>
      <form noValidate onSubmit={submit} className="d-flex flex-column gap-3">
        <FormControl required>
          <FormControl.Label>Address</FormControl.Label>
          <TextInput block value={address} placeholder="one@example.com two@example.com" onChange={(e) => setAddress(e.currentTarget.value)} validationStatus={addressError ? 'error' : undefined} />
          {addressError ? <FormControl.Validation variant="error">{addressError}</FormControl.Validation> : null}
          <FormControl.Caption>Whitespace separated email addresses (at most two).</FormControl.Caption>
        </FormControl>
        <FormControl>
          <FormControl.Label>Approved header</FormControl.Label>
          <TextInput block value={secret} onChange={(e) => setSecret(e.currentTarget.value)} />
          <FormControl.Caption>
            Sets the <code>Approved</code> header to automatically approve the message in a read-only or moderated mailing list.
          </FormControl.Caption>
        </FormControl>
        <FormControl>
          <Checkbox checked={active} onChange={(e) => setActive(e.currentTarget.checked)} />
          <FormControl.Label>Active</FormControl.Label>
          <FormControl.Caption>
            We will send notification emails to the listed addresses when a <code>push</code> event is triggered.
          </FormControl.Caption>
        </FormControl>
        {error ? <ErrorBox error={error} /> : null}
        <div>
          <Button type="submit" variant="primary" disabled={busy}>
            {isNew ? 'Setup notifications' : 'Update settings'}
          </Button>
        </div>
      </form>
    </div>
  );
}
