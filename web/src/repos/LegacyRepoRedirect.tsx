import { useEffect } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { useApi } from '../app/ApiContext';
import { legacyToPublic } from '../app/paths';
import { ErrorBox, useAsync } from '../components/common';

/** Redirect old `#/repo/{id}/{tab}?ref=&path=&base=&head=` links to the public URL of the repository. */
export function LegacyRepoRedirect() {
  const { id = '', tab } = useParams();
  const [q] = useSearchParams();
  const { api } = useApi();
  const navigate = useNavigate();
  const state = useAsync(() => api.repoById(id), [api, id]);
  useEffect(() => {
    if (state.status !== 'ok') return;
    const [owner = '', repo = ''] = state.data.full_name.split('/');
    void navigate(legacyToPublic({ owner, repo }, tab, q, state.data.default_branch), { replace: true });
  }, [state, tab, q, navigate]);
  return state.status === 'error' ? <ErrorBox error={state.error} /> : <p aria-busy="true">Opening repository…</p>;
}
