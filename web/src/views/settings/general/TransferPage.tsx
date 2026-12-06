/**
 * Transfer repository page (`/{owner}/{repo}/settings/transfer`, legacy `transfer_repo_path`,
 * linked from the Danger Zone). Legacy renders it with a React app from
 * Repos::TransferController#show whose package is not in the frontend dump, so the page is built
 * with Primer React from the controller payload (new owner, repository name, pending transfer)
 * and the repository creation form conventions (owner / name fields, typed confirmation).
 *
 * Endpoint: POST /repos/{o}/{r}/transfer {new_owner, new_name} (gitvault-api-repo-admin, not
 * mounted yet; a 404 shows the not-available note).
 */
import { AlertIcon } from '@primer/octicons-react';
import { Button, Flash, FormControl, TextInput } from '@primer/react';
import { useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';

import { useApi } from '../../../app/ApiContext';
import { repoPath } from '../../../app/paths';
import { transferRepo } from '../../../api/settings/repo';
import { ErrorBox } from '../../../components/common';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { BorderBox, BoxRow, NotAvailable, Subhead, isNotServed } from '../components';
import { confirmMatches } from './merge-messages';

export function TransferPage() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const navigate = useNavigate();
  const [owner, setOwner] = useState('');
  const [name, setName] = useState(repo.name);
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [done, setDone] = useState<string | null>(null);
  const ok = owner.trim() !== '' && owner.trim() !== repo.owner.login && name.trim() !== '' && confirmMatches(typed, repo.full_name);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!ok) return;
    setBusy(true);
    setError(null);
    transferRepo(api, loc, { new_owner: owner.trim(), new_name: name.trim() !== repo.name ? name.trim() : undefined }).then(
      () => setDone(owner.trim()),
      (err: unknown) => (setError(err), setBusy(false)),
    );
  };

  if (done)
    return (
      <>
        <Subhead>Transfer repository</Subhead>
        <Flash variant="success">
          This repository is being transferred to <strong>@{done}</strong>. The new owner may need to accept the transfer before it completes.
        </Flash>
        <Button className="mt-3" onClick={() => navigate(repoPath(loc))}>
          Back to the repository
        </Button>
      </>
    );

  return (
    <>
      <Subhead>Transfer repository</Subhead>
      <form onSubmit={submit}>
        <BorderBox>
          <BoxRow>
            <h3 className="f4 mb-2">New owner</h3>
            <FormControl required>
              <FormControl.Label>Organization or username</FormControl.Label>
              <TextInput block value={owner} placeholder="Type an organization or username" onChange={(e) => setOwner(e.currentTarget.value)} />
              <FormControl.Caption>Transfer this repository to another user or to an organization where you have the ability to create repositories.</FormControl.Caption>
            </FormControl>
          </BoxRow>
          <BoxRow>
            <h3 className="f4 mb-2">Repository name</h3>
            <FormControl required>
              <FormControl.Label>New repository name</FormControl.Label>
              <TextInput block value={name} maxLength={100} onChange={(e) => setName(e.currentTarget.value)} />
            </FormControl>
          </BoxRow>
          <BoxRow>
            <Flash variant="warning">
              <AlertIcon /> Unexpected bad things will happen if you don’t read this!
            </Flash>
            <ul className="ml-4 mt-3 mb-3">
              <li>Collaborators, teams and invitations will be updated for the new owner.</li>
              <li>Issues, pull requests, wiki, stars and watchers move with the repository.</li>
              <li>Links and git remotes to the old location will be redirected.</li>
              <li>GitVault Pages and published packages may need to be reconfigured.</li>
            </ul>
            <FormControl required>
              <FormControl.Label>To confirm, type "{repo.full_name}" in the box below</FormControl.Label>
              <TextInput block autoComplete="off" value={typed} onChange={(e) => setTyped(e.currentTarget.value)} />
            </FormControl>
          </BoxRow>
        </BorderBox>
        {error ? <div className="mt-3">{isNotServed(error) ? <NotAvailable>This GitVault server does not support repository transfers yet.</NotAvailable> : <ErrorBox error={error} />}</div> : null}
        <Button type="submit" variant="danger" className="mt-3" disabled={busy || !ok}>
          I understand, transfer this repository.
        </Button>
      </form>
    </>
  );
}
