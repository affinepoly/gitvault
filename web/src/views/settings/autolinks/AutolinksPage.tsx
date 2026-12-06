/**
 * Autolink references, from /work/decoded/app/views/settings/key_links/:
 * index.html.erb (Subhead with "Add autolink reference", the two intro paragraphs, a Box of
 * `_key_link` rows "PREFIX1a23v → URL" with the Alphanumeric/Numeric label and Remove, or a
 * blankslate), new.html.erb (Alphanumeric / Numeric radios, Reference prefix and Target URL
 * groups, the `_preview` flash once the key link is valid, "Add autolink reference").
 *
 * Changes: data from `GET/POST/DELETE /repos/{o}/{r}/autolinks`; the preview and the KeyLink
 * validations run in the browser (autolink.ts) instead of the `check_key_links` request.
 */
import { LinkIcon } from '@primer/octicons-react';
import { Button, Flash, FormControl, Label, TextInput } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { autolinks as listAutolinks, createAutolink, deleteAutolink } from '../../../api/settings/keys';
import { ErrorBox } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { BorderBox, BoxRow, Note, SettingsAsync, Subhead, settingsStyles, useSettingsData } from '../components';
import { settingsPaths } from '../paths';
import hs from '../hooks/hooks.module.css';
import { URL_NUMBER_TEMPLATE, exampleKey, exampleUrl, previewable, validateAutolink, type AutolinkErrors } from './autolink';

const newPath = (base: string) => `${base}/new`;

export function AutolinksPage() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const [version, setVersion] = useState(0);
  const [error, setError] = useState<unknown>(null);
  const state = useSettingsData(() => listAutolinks(api, loc), [api, loc, version]);
  const remove = async (id: number) => {
    setError(null);
    try {
      await deleteAutolink(api, loc, id);
      setVersion((v) => v + 1);
    } catch (e) {
      setError(e);
    }
  };
  return (
    <>
      <Subhead
        actions={
          <Button as={Link} to={newPath(settingsPaths.autolinks(loc))} size="small">
            Add autolink reference
          </Button>
        }
      >
        Autolink references
      </Subhead>
      <p>
        References to GitVault issues, pull requests, and commits are automatically converted into links. Configure your own autolink references for non-GitVault URLs.{' '}
        <a href="https://docs.gitvault.com/articles/autolinked-references-and-urls/">Learn more about automatic autolinks.</a>
      </p>
      <p>
        Autolinks can be either alphanumeric or numeric.{' '}
        <a href="https://docs.gitvault.com/repositories/managing-your-repositorys-settings-and-features/managing-repository-settings/configuring-autolinks-to-reference-external-resources">
          Read more about the differences between the two.
        </a>
      </p>
      {error ? (
        <div className="mb-3">
          <ErrorBox error={error} />
        </div>
      ) : null}
      <SettingsAsync state={state} label="Loading autolink references…">
        {(links) =>
          links.length ? (
            <BorderBox className="mb-6">
              <div className="d-flex flex-column">
                {links.map((l) => (
                  <BoxRow key={l.id} className="width-full d-flex flex-items-center">
                    <span className="flex-1">
                      {exampleKey(l)} &nbsp;&rarr;&nbsp; {exampleUrl(l)} <Label variant="accent">{l.is_alphanumeric ? 'Alphanumeric' : 'Numeric'}</Label>
                    </span>
                    <Button size="small" variant="danger" onClick={() => void remove(l.id)}>
                      Remove
                    </Button>
                  </BoxRow>
                ))}
              </div>
            </BorderBox>
          ) : (
            <Blankslate>
              <Blankslate.Visual>
                <LinkIcon size="medium" />
              </Blankslate.Visual>
              <Blankslate.Heading as="h2">No custom autolink references have been created yet.</Blankslate.Heading>
            </Blankslate>
          )
        }
      </SettingsAsync>
    </>
  );
}

export function NewAutolinkPage() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const navigate = useNavigate();
  const existing = useSettingsData(() => listAutolinks(api, loc), [api, loc]);
  const prefixes = existing.status === 'ok' ? existing.data.map((l) => l.key_prefix) : [];
  const [alnum, setAlnum] = useState(true);
  const [prefix, setPrefix] = useState('');
  const [url, setUrl] = useState('');
  const [errors, setErrors] = useState<AutolinkErrors>({});
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const input = { key_prefix: prefix, url_template: url, is_alphanumeric: alnum };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const errs = validateAutolink(input, prefixes);
    setErrors(errs);
    if (Object.keys(errs).length) return;
    setBusy(true);
    setError(null);
    try {
      await createAutolink(api, loc, input);
      navigate(settingsPaths.autolinks(loc));
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };

  return (
    <>
      <Subhead>
        <Link to={settingsPaths.autolinks(loc)} className={hs.breadcrumb}>
          Autolink references
        </Link>{' '}
        / Add new
      </Subhead>
      <form onSubmit={(e) => void submit(e)} noValidate>
        {error ? <ErrorBox error={error} /> : null}
        {errors.base ? <Flash variant="danger">{errors.base}</Flash> : null}
        <div className={`${hs.choice} my-3`}>
          <input type="radio" name="is_alphanumeric" id="key-link-alnum" checked={alnum} onChange={() => setAlnum(true)} />
          <label htmlFor="key-link-alnum" className="text-bold">
            Alphanumeric
          </label>
          <Note>
            Alphanumeric autolinks match <code>A-Z</code>, <code>0-9</code>, and <code>-</code>. They are not case sensitive.
          </Note>
        </div>
        <div className={`${hs.choice} my-3`}>
          <input type="radio" name="is_alphanumeric" id="key-link-num" checked={!alnum} onChange={() => setAlnum(false)} />
          <label htmlFor="key-link-num" className="text-bold">
            Numeric
          </label>
          <Note>
            Numeric autolinks only match <code>0-9</code>.
          </Note>
        </div>
        <FormControl required className={settingsStyles.formGroup}>
          <FormControl.Label>Reference prefix</FormControl.Label>
          <TextInput value={prefix} onChange={(e) => setPrefix(e.target.value)} placeholder="TICKET-" validationStatus={errors.key_prefix ? 'error' : undefined} />
          <FormControl.Caption>This prefix appended by a string will generate a link any time it is found in an issue, pull request, or commit.</FormControl.Caption>
          {errors.key_prefix ? <FormControl.Validation variant="error">{errors.key_prefix}</FormControl.Validation> : null}
        </FormControl>
        <FormControl required className={settingsStyles.formGroup}>
          <FormControl.Label>Target URL</FormControl.Label>
          <TextInput block value={url} onChange={(e) => setUrl(e.target.value)} placeholder={`https://example.com/TICKET?query=${URL_NUMBER_TEMPLATE}`} validationStatus={errors.url_template ? 'error' : undefined} />
          <FormControl.Caption>
            The URL must contain <code>{URL_NUMBER_TEMPLATE}</code> for the reference number.
          </FormControl.Caption>
          {errors.url_template ? <FormControl.Validation variant="error">{errors.url_template}</FormControl.Validation> : null}
        </FormControl>
        {previewable(input, prefixes) ? (
          <Flash variant="warning" className="my-4">
            <strong>Preview:</strong> {exampleKey(input)} &rarr; {exampleUrl(input)}
          </Flash>
        ) : null}
        <Button type="submit" variant="primary" disabled={busy}>
          Add autolink reference
        </Button>
      </form>
    </>
  );
}
