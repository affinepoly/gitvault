import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { useApi } from '../app/ApiContext';
import { repoPath } from '../app/paths';
import { Async, Sha, plural, useAsync } from '../components/common';
import { Icon } from '../components/Icon';
import AheadBehindCount, { AheadBehindCountWidth } from '../legacy/repos-branches/AheadBehindCount';
import layout from '../legacy/repos-branches/Layout.module.css';
import table from '../legacy/repos-branches/BranchesTable.module.css';
import type { ShortBranch } from '../api';
import type { ViewProps } from './RepoPage';

/** Ahead/behind needs one compare request per branch, so only the first few are measured. */
const AHEAD_BEHIND_LIMIT = 20;

type Counts = Record<string, { ahead: number; behind: number } | 'error'>;

/** Branch list after the legacy repos-branches Overview + BranchesTable (table layout, labels, compare button, ahead/behind bars). */
export function BranchesView({ id, repo }: ViewProps) {
  const { api } = useApi();
  const state = useAsync(() => api.branches(id), [api, id]);
  return (
    <Async state={state}>
      {(branches) => <BranchesTable id={id} defaultBranch={repo.default_branch} branches={branches} />}
    </Async>
  );
}

function BranchesTable({ id, defaultBranch, branches }: { id: string; defaultBranch: string; branches: ShortBranch[] }) {
  const { api } = useApi();
  const sorted = [...branches].sort((a, b) => (a.name === defaultBranch ? -1 : b.name === defaultBranch ? 1 : a.name.localeCompare(b.name)));
  const [counts, setCounts] = useState<Counts>({});
  useEffect(() => {
    let live = true;
    const targets = sorted.filter((b) => b.name !== defaultBranch).slice(0, AHEAD_BEHIND_LIMIT);
    for (const b of targets) {
      api.compare(id, defaultBranch, b.name).then(
        (c) => live && setCounts((m) => ({ ...m, [b.name]: { ahead: c.ahead_by, behind: c.behind_by } })),
        () => live && setCounts((m) => ({ ...m, [b.name]: 'error' })),
      );
    }
    return () => {
      live = false;
    };
    // `sorted` derives from `branches`.
  }, [api, id, defaultBranch, branches]);
  const values = Object.values(counts).filter((c) => c !== 'error');
  const maxDiverged = Math.max(1, ...values.map((c) => Math.max(c.ahead, c.behind)));

  return (
    <div className={`${layout.ContentContainer} ContentContainer`}>
      <div className={`${layout.HeaderContainer} HeaderContainer`}>
        <h2 className={`${layout.Heading} Heading`} style={{ margin: 0 }}>Branches</h2>
        <span className="muted">{plural(branches.length, 'branch', 'branches')}</span>
      </div>
      <div className="Box">
        <table className="BranchTable">
          <thead>
            <tr>
              <th scope="col">Branch</th>
              <th scope="col" className="hide-on-mobile">Commit</th>
              <th scope="col" className="hide-on-mobile" style={{ width: AheadBehindCountWidth + 32 }}>Behind | Ahead</th>
              <th scope="col"><span className="sr-only">Actions</span></th>
            </tr>
          </thead>
          <tbody>
            {sorted.map((b) => {
              const c = counts[b.name];
              return (
                <tr key={b.name}>
                  <td>
                    <span className="branch-name">
                      <Link to={repoPath(id, 'code', { ref: b.name })}>{b.name}</Link>
                      {b.name === defaultBranch ? <span className="Label Label--accent">Default</span> : null}
                      {b.protected ? (
                        <span className="Label" title="Protected branch">
                          <Icon name="shield" /> Protected
                        </span>
                      ) : null}
                    </span>
                  </td>
                  <td className="hide-on-mobile"><Sha sha={b.commit.sha} /></td>
                  <td className="hide-on-mobile">
                    <div className={table.VerticallyCenteredCellBase}>
                      {b.name === defaultBranch ? (
                        <span className={`${table.BorderedText} muted`}>Default</span>
                      ) : c === undefined ? (
                        <span className="muted" aria-busy="true">…</span>
                      ) : c === 'error' ? (
                        <span className="muted">n/a</span>
                      ) : (
                        <AheadBehindCount aheadCount={c.ahead} behindCount={c.behind} maxDiverged={maxDiverged} />
                      )}
                    </div>
                  </td>
                  <td className="actions">
                    {b.name !== defaultBranch ? (
                      <Link className="btn" to={repoPath(id, 'compare', { base: defaultBranch, head: b.name })}>
                        <Icon name="git-compare" />
                        Compare
                      </Link>
                    ) : null}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {branches.length - 1 > AHEAD_BEHIND_LIMIT ? (
        <p className="muted">Ahead/behind counts are shown for the first {AHEAD_BEHIND_LIMIT} branches only.</p>
      ) : null}
    </div>
  );
}
