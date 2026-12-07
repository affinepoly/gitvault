/**
 * Deploy keys, from /work/decoded/app/views/edit_repositories/pages/deploy_keys.html.erb,
 * edit_repositories/_deploy_key.html.erb and pages/new_key.html.erb with
 * forms/edit_repositories/deploy_keys/new_key_form (+ key_caption, read_only_caption):
 * - list: GitVault Apps banner, Subhead with "Add deploy key", description, a Box with the
 *   "N deploy keys" header and one row per key (key icon, SSH label, title, fingerprint, added
 *   date and creator, last use and read/write), or a bordered blankslate;
 * - delete: details dialog "Are you sure you want to delete this SSH key?";
 * - new: "Deploy keys / Add new" with Title, Key (9 rows) and "Allow write access".
 *
 * Changes: data from `GET/POST/DELETE /repos/{o}/{r}/keys`; the fingerprint is computed in the
 * browser (the REST payload has none); the "Approve" button for unverified keys and the
 * organization deploy key policy (deploy-key-policy-warning-element) are not offered.
 */
import { HubotIcon, KeyIcon } from '@primer/octicons-react';
import { Banner, Button, Checkbox, FormControl, Label, TextInput, Textarea } from '@primer/react';
import { RelativeTime } from '../../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { useEffect, useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { createDeployKey, deleteDeployKey, deployKeys, type DeployKey } from '../../../api/settings/keys';
import { ErrorBox, plural } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { BorderBox, BoxRow, SettingsAsync, Subhead, settingsStyles, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { ConfirmDialog } from '../hooks/ConfirmDialog';
import hs from '../hooks/hooks.module.css';
import { KEY_TYPES, fingerprint, lastAccessDescription, permissionsText, validateDeployKey, type DeployKeyErrors } from './deploy-key';
import s from './keys.module.css';

const DOCS = 'https://docs.gitvault.com/authentication/managing-deploy-keys';

export function DeployKeysPage() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const [version, setVersion] = useState(0);
  const state = useSettingsData(() => deployKeys(api, loc), [api, loc, version]);
  const [deleting, setDeleting] = useState<DeployKey | null>(null);
  return (
    <>
      <Banner
        className="mb-3"
        title="GitVault Apps"
        hideTitle
        variant="info"
        icon={<HubotIcon />}
        description={
          <>
            We recommend using <a href="https://docs.gitvault.com/apps/about-creating-gitvault-apps">GitVault Apps</a> instead for fine grained control over repositories and{' '}
            <a href="https://docs.gitvault.com/apps/about-gitvault-apps-enhanced-security">enhanced security</a>.
          </>
        }
      />
      <Subhead
        actions={
          <Button as={Link} to={settingsPaths.newKey(loc)} variant="primary" size="small">
            Add deploy key
          </Button>
        }
      >
        Deploy keys
      </Subhead>
      <p className={`${settingsStyles.subheadDescription} mb-4`}>
        <a href={DOCS}>Deploy keys</a> use an SSH key to grant readonly or write access to a single repository. They are not protected by a passphrase and can be a security risk if
        your server is compromised. If you have a complex project or want more fine-grain control over permissions, consider using{' '}
        <a href="https://docs.gitvault.com/apps/overview">GitVault Apps</a> instead.
      </p>
      <SettingsAsync state={state} label="Loading deploy keys…">
        {(keys) =>
          keys.length ? (
            <BorderBox>
              <div className={s.countHeader}>{plural(keys.length, 'deploy key')}</div>
              <ul className={settingsStyles.boxList}>
                {keys.map((k) => (
                  <DeployKeyRow key={k.id} deployKey={k} onDelete={() => setDeleting(k)} />
                ))}
              </ul>
            </BorderBox>
          ) : (
            <Blankslate border>
              <Blankslate.Heading as="h2">There are no deploy keys for this repository</Blankslate.Heading>
              <Blankslate.Description>
                Check out our <a href={DOCS}>guide on deploy keys</a> to learn more.
              </Blankslate.Description>
            </Blankslate>
          )
        }
      </SettingsAsync>
      {deleting ? (
        <ConfirmDialog
          title="Are you sure you want to delete this SSH key?"
          confirmLabel="I understand, delete this SSH key"
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await deleteDeployKey(api, loc, deleting.id);
            setDeleting(null);
            setVersion((v) => v + 1);
          }}
        >
          <p className="m-0">
            This action <strong>cannot</strong> be undone. This will permanently delete the SSH key, and if you&apos;d like to use it in the future, you will need to upload it
            again.
          </p>
        </ConfirmDialog>
      ) : null}
    </>
  );
}

/** `PublicKey#recent?`: used within the last week. */
const isRecent = (k: DeployKey) => !!k.last_used && Date.now() - Date.parse(k.last_used) < 7 * 86_400_000;

function DeployKeyRow({ deployKey: k, onDelete }: { deployKey: DeployKey; onDelete: () => void }) {
  const [fp, setFp] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    void fingerprint(k.key).then((f) => live && setFp(f));
    return () => {
      live = false;
    };
  }, [k.key]);
  const iconClass = !k.verified ? s.iconUnverified : isRecent(k) ? s.iconRecent : undefined;
  return (
    <BoxRow as="li" className={s.row}>
      <span className={s.iconColumn}>
        <span className={iconClass}>
          <KeyIcon size={32} />
        </span>
        <Label className="mt-2">SSH</Label>
      </span>
      <span className={s.details}>
        <strong className="d-block">{k.title}</strong>
        <span className={s.fingerprint}>
          <code>{fp ?? ''}</code>
        </span>
        <span className="fgColor-muted d-block">
          Added <RelativeTime date={new Date(k.created_at)} threshold="PT0S" month="short" day="numeric" year="numeric" />
          {k.added_by ? (
            <>
              {' '}
              by <strong>@{k.added_by}</strong>
            </>
          ) : null}
        </span>
        <span className="fgColor-muted d-block">
          {k.verified ? <span>{lastAccessDescription(k.last_used)}</span> : <span className="fgColor-danger">This key has not been approved.</span>}
          {permissionsText(k.read_only)}
        </span>
      </span>
      <span className="d-flex flex-items-center">
        <Button size="small" variant="danger" onClick={onDelete} aria-label={`Delete ${k.title}`}>
          Delete
        </Button>
      </span>
    </BoxRow>
  );
}

export function NewDeployKeyPage() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const navigate = useNavigate();
  const [title, setTitle] = useState('');
  const [key, setKey] = useState('');
  const [write, setWrite] = useState(false);
  const [errors, setErrors] = useState<DeployKeyErrors>({});
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const errs = validateDeployKey(title, key);
    setErrors(errs);
    if (Object.keys(errs).length) return;
    setBusy(true);
    setError(null);
    try {
      await createDeployKey(api, loc, { title: title.trim(), key: key.trim(), read_only: !write });
      navigate(settingsPaths.keys(loc));
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };

  return (
    <>
      <Subhead>
        <Link to={settingsPaths.keys(loc)} className={hs.breadcrumb}>
          Deploy keys
        </Link>{' '}
        / Add new
      </Subhead>
      <form onSubmit={(e) => void submit(e)} noValidate>
        {error ? (
          <div className="mb-3">
            <ErrorBox error={error} />
          </div>
        ) : null}
        <FormControl className="mb-3">
          <FormControl.Label>Title</FormControl.Label>
          <TextInput block value={title} onChange={(e) => setTitle(e.target.value)} validationStatus={errors.title ? 'error' : undefined} />
          {errors.title ? <FormControl.Validation variant="error">{errors.title}</FormControl.Validation> : null}
        </FormControl>
        <FormControl className="mb-3">
          <FormControl.Label>Key</FormControl.Label>
          <Textarea block rows={9} value={key} onChange={(e) => setKey(e.target.value)} validationStatus={errors.key ? 'error' : undefined} className="text-mono" />
          <FormControl.Caption>
            Begins with{' '}
            {KEY_TYPES.map((t, i) => (
              <span key={t}>
                <span className="text-nowrap">&apos;{t}&apos;</span>
                {i < KEY_TYPES.length - 2 ? ', ' : i === KEY_TYPES.length - 2 ? ', or ' : '.'}
              </span>
            ))}
          </FormControl.Caption>
          {errors.key ? <FormControl.Validation variant="error">{errors.key}</FormControl.Validation> : null}
        </FormControl>
        <FormControl className="mb-3">
          <Checkbox checked={write} onChange={(e) => setWrite(e.target.checked)} />
          <FormControl.Label>Allow write access</FormControl.Label>
          <FormControl.Caption>
            Can this key be used to <strong>push</strong> to this repository? Deploy keys always have pull access.
          </FormControl.Caption>
        </FormControl>
        <div>
          <Button type="submit" variant="primary" disabled={busy}>
            Add key
          </Button>
        </div>
      </form>
    </>
  );
}
