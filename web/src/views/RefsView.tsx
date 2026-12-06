/*
 * Refs page (all `refs/*`, from `git/matching-refs/`). It sits next to Releases like the legacy
 * Tags page (Releases | Tags sub-navigation) and uses the legacy list-box look: a bordered box
 * with a muted header and one row per ref (icon, name, kind, commit).
 */
import { GitBranchIcon, GitCommitIcon, TagIcon } from '@primer/octicons-react';
import { Label } from '@primer/react';
import { Link } from 'react-router-dom';

import type { Ref } from '../api';
import { useApi } from '../app/ApiContext';
import { commitPath, refsPath, releasesPath, treePath } from '../app/paths';
import { Async, useAsync } from '../components/common';
import { useCurrentRepo } from '../repos/RepoContext';
import styles from './RefsView.module.css';
import rel from './ReleasesView.module.css';
import legacy from '../styles/legacy.module.css';
import { clsx } from 'clsx';

const kindOf = (r: Ref) => (r.ref.startsWith('refs/heads/') ? 'branch' : r.ref.startsWith('refs/tags/') ? 'tag' : 'other');
const shortName = (r: Ref) => r.ref.replace(/^refs\/(heads|tags)\//, '');

export function RefsView() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const state = useAsync(() => api.refs(loc), [api, loc]);
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <div className={rel.Head}>
        <nav className={rel.SubNav} aria-label="Releases and Tags">
          <Link to={releasesPath(loc)} className={rel.SubNavItem}>
            Releases
          </Link>
          <Link to={refsPath(loc)} aria-current="page" className={rel.SubNavItem}>
            Tags
          </Link>
        </nav>
      </div>
      <Async state={state} label="Loading refs…">
        {(refs) => (
          <div className={styles.Box}>
            <div className={styles.Header}>
              <h1 className={styles.Heading}>
                <TagIcon /> Refs
              </h1>
              <span className="fgColor-muted f6">{refs.length} total</span>
            </div>
            <ul className={styles.List}>
              {refs.filter((r) => typeof r?.object?.sha === 'string' && typeof r.ref === 'string').map((r) => {
                const kind = kindOf(r);
                const Icon = kind === 'branch' ? GitBranchIcon : kind === 'tag' ? TagIcon : GitCommitIcon;
                return (
                  <li key={r.ref} className={styles.Row}>
                    <Icon className="fgColor-muted" />
                    <div className={styles.Name}>
                      {kind === 'other' ? (
                        <code>{r.ref}</code>
                      ) : (
                        <Link to={treePath(loc, shortName(r))} className={clsx(legacy.linkPrimary, 'text-bold')}>
                          {shortName(r)}
                        </Link>
                      )}
                      <span className="fgColor-muted f6 ml-2">{r.ref}</span>
                    </div>
                    <Label variant={kind === 'branch' ? 'accent' : kind === 'tag' ? 'success' : 'secondary'}>{kind === 'other' ? r.object.type : kind}</Label>
                    <Link to={commitPath(loc, r.object.sha)} className={clsx(styles.Sha, legacy.linkSecondary)}>
                      <GitCommitIcon /> {r.object.sha.slice(0, 7)}
                    </Link>
                  </li>
                );
              })}
              {refs.length === 0 ? <li className={`${styles.Row} fgColor-muted`}>No refs.</li> : null}
            </ul>
          </div>
        )}
      </Async>
    </div>
  );
}
