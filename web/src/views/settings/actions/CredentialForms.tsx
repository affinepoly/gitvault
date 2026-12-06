/**
 * New / update pages for repository Actions secrets and variables:
 * - /work/decoded/app/views/edit_repositories/pages/secrets/new_secret.html.erb with
 *   app/forms/actions/secrets/add_secret_form.rb (Name, Secret textarea of 9 rows, "Add secret")
 * - secrets/edit.html.erb (secret name in `code.f3`, Value, "Update secret")
 * - variables/new_variable.html.erb and edit_variable.html.erb (plain-text note, Name with the
 *   naming rules list and inline validation of the `variables-input` element, Value)
 *
 * Changes: Primer React FormControl replaces the Rails form builders (same Primer form look);
 * secret values are sealed in the browser with the repository public key (crypto_box_seal, see
 * src/legacy/encryption) and sent as `encrypted_value`; nothing ever reads a secret value back.
 */
import { AlertFillIcon } from '@primer/octicons-react';
import { Button, Flash, FormControl, Link as PrimerLink, Textarea, TextInput } from '@primer/react';
import { useState, type FormEvent } from 'react';
import { useNavigate, useParams } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { createVariable, credentialNameError, getVariable, putSecret, secretsPublicKey, updateVariable, type PublicKey } from '../../../api/settings/actions';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { NotAvailable, SettingsAsync, isNotServed, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import { CrumbSubhead, errorMessage } from './shared';
import s from './actions.module.css';

function ServerError({ message }: { message: string | null }) {
  return message ? (
    <Flash variant="danger" className="mb-3">
      {message}
    </Flash>
  ) : null;
}

/** Secret form: new (name + value) or update (value only). */
function SecretForm({ name: fixedName, publicKey }: { name?: string; publicKey: PublicKey }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const [name, setName] = useState(fixedName ?? '');
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [touched, setTouched] = useState(false);
  const nameError = fixedName ? null : credentialNameError(name, 'secret');

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setTouched(true);
    if (nameError || !value) return;
    setBusy(true);
    setError(null);
    try {
      await putSecret(api, loc, (fixedName ?? name).toUpperCase(), value, undefined, publicKey);
      setValue('');
      navigate(settingsPaths.secrets(loc));
    } catch (err) {
      setError(isNotServed(err) ? 'This GitVault server does not store secrets yet.' : errorMessage(err, 'An error occurred while saving your secret, please try again'));
      setBusy(false);
    }
  };

  return (
    <form onSubmit={(e) => void submit(e)} className={s.form} autoComplete="off">
      <ServerError message={error} />
      {fixedName ? null : (
        <FormControl required>
          <FormControl.Label>Name</FormControl.Label>
          <TextInput name="secret_name" placeholder="YOUR_SECRET_NAME" value={name} onChange={(e) => setName(e.target.value)} maxLength={255} block validationStatus={touched && nameError ? 'error' : undefined} />
          {touched && nameError ? <FormControl.Validation variant="error">{nameError}</FormControl.Validation> : null}
        </FormControl>
      )}
      <FormControl required>
        <FormControl.Label>{fixedName ? 'Value' : 'Secret'}</FormControl.Label>
        {/* Write-only: never prefilled, not stored in the URL or storage, cleared after saving. */}
        <Textarea name="secret_value" rows={9} value={value} onChange={(e) => setValue(e.target.value)} block spellCheck={false} validationStatus={touched && !value ? 'error' : undefined} />
        {touched && !value ? <FormControl.Validation variant="error">Value is required</FormControl.Validation> : null}
      </FormControl>
      <div>
        <Button type="submit" variant="primary" disabled={busy}>
          {busy ? (fixedName ? 'Updating…' : 'Adding…') : fixedName ? 'Update secret' : 'Add secret'}
        </Button>
      </div>
    </form>
  );
}

export function NewSecretPage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const state = useSettingsData(() => secretsPublicKey(api, loc), [api, loc]);
  return (
    <>
      <CrumbSubhead to={settingsPaths.secrets(loc)} label="Actions secrets">
        New secret
      </CrumbSubhead>
      <SettingsAsync state={state} label="Loading…" notAvailable={<NotAvailable>This GitVault server does not store Actions secrets yet.</NotAvailable>}>
        {(key) => <SecretForm publicKey={key} />}
      </SettingsAsync>
    </>
  );
}

export function EditSecretPage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const { name = '' } = useParams();
  const state = useSettingsData(() => secretsPublicKey(api, loc), [api, loc]);
  return (
    <>
      <CrumbSubhead to={settingsPaths.secrets(loc)} label="Actions secrets">
        Update secret
      </CrumbSubhead>
      <code className={s.secretName}>{name}</code>
      <SettingsAsync state={state} label="Loading…" notAvailable={<NotAvailable>This GitVault server does not store Actions secrets yet.</NotAvailable>}>
        {(key) => <SecretForm name={name} publicKey={key} />}
      </SettingsAsync>
    </>
  );
}

function VariableForm({ original }: { original?: { name: string; value: string } }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const [name, setName] = useState(original?.name ?? '');
  const [value, setValue] = useState(original?.value ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const nameError = name ? credentialNameError(name, 'variable') : null;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name || nameError || !value) return;
    setBusy(true);
    setError(null);
    try {
      if (original) await updateVariable(api, loc, original.name, { name: name.toUpperCase(), value });
      else await createVariable(api, loc, name.toUpperCase(), value);
      navigate(settingsPaths.variables(loc));
    } catch (err) {
      setError(isNotServed(err) ? 'This GitVault server does not store variables yet.' : errorMessage(err, 'An error occurred while saving your variable, please try again'));
      setBusy(false);
    }
  };

  return (
    <form onSubmit={(e) => void submit(e)} className={s.form} autoComplete="off">
      <ServerError message={error} />
      <FormControl required>
        <FormControl.Label>Name</FormControl.Label>
        <TextInput name={original ? 'variable_updated_name' : 'variable_name'} value={name} onChange={(e) => setName(e.target.value)} maxLength={255} block validationStatus={nameError ? 'error' : undefined} aria-details="variable_validation_rules" />
      </FormControl>
      <div id="variable_validation_rules" className={s.rules}>
        <ul>
          <li>Variable names may only contain alphanumeric characters ([a-z], [A-Z], [0-9]) or underscores (_).</li>
          <li>Variable names cannot start with a number.</li>
          <li>
            Variable names cannot start with <code>GITVAULT_</code> prefix.
          </li>
        </ul>
      </div>
      {nameError ? (
        <div role="alert">
          <AlertFillIcon className="fgColor-danger mr-1" />
          <span className="fgColor-danger">{nameError}</span>
        </div>
      ) : null}
      <FormControl required>
        <FormControl.Label>Value</FormControl.Label>
        <Textarea name="variable_value" value={value} onChange={(e) => setValue(e.target.value)} block maxLength={48 * 1024} />
      </FormControl>
      <div>
        <Button type="submit" variant="primary" disabled={busy || !name || !!nameError || !value}>
          {original ? 'Update variable' : 'Add variable'}
        </Button>
      </div>
    </form>
  );
}

function VariableNote() {
  const { loc } = useCurrentRepo();
  return (
    <p>
      Note: Variable values are exposed as plain text. If you need to encrypt and mask sensitive information,{' '}
      <PrimerLink inline href={`#${settingsPaths.newSecret(loc)}`}>
        create a secret
      </PrimerLink>{' '}
      instead.
    </p>
  );
}

export function NewVariablePage() {
  const { loc } = useCurrentRepo();
  return (
    <>
      <CrumbSubhead to={settingsPaths.variables(loc)} label="Actions variables">
        New variable
      </CrumbSubhead>
      <VariableNote />
      <VariableForm />
    </>
  );
}

export function EditVariablePage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const { name = '' } = useParams();
  const state = useSettingsData(() => getVariable(api, loc, name), [api, loc, name]);
  return (
    <>
      <CrumbSubhead to={settingsPaths.variables(loc)} label="Actions variables">
        Update variable
      </CrumbSubhead>
      <VariableNote />
      <SettingsAsync state={state} label="Loading variable…">
        {(v) => <VariableForm original={{ name: v.name, value: v.value }} />}
      </SettingsAsync>
    </>
  );
}
