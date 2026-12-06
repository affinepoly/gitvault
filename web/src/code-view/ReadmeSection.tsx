import { decodeBlob, type Tree } from '../api';
import { useApi } from '../app/ApiContext';
import type { RepoLoc } from '../app/paths';
import { useAsync } from '../components/common';
import { findReadme } from './data';
import { ReadmeBox } from './Readme';

/** README of a directory listing, if it has one (loaded with `git/blobs`). */
export function ReadmeSection({ loc, refName, dir, tree }: { loc: RepoLoc; refName: string; dir: string; tree: Tree }) {
  const { api } = useApi();
  const entry = findReadme(tree);
  const state = useAsync(async () => {
    if (!entry) return null;
    const b = await api.blob(loc, entry.sha);
    return b.encoding === 'base64' ? decodeBlob(b.content) : b.content;
  }, [api, loc, entry?.sha]);
  if (!entry || state.status !== 'ok' || state.data === null) return null;
  return (
    <div id="readme">
      <ReadmeBox loc={loc} refName={refName} dir={dir} name={entry.path} text={state.data} />
    </div>
  );
}
