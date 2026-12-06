/**
 * Network (`#/{owner}/{repo}/network`). Server-rendered in legacy
 * (/work/decoded/app/views/network/show.html.erb): borderless Subhead "Network graph", the
 * "Timeline of the most recent commits…" info line, and a bordered `<network-graph>` canvas fed
 * by Rails-only `network_meta` / `network_chunk` JSON (packages/network-graph-element).
 *
 * Simplified here: those network endpoints have no REST equivalent, so the graph is an SVG of the
 * default branch only, from `GET /repos/{o}/{r}/commits?sha={default}&per_page=50`: the legacy
 * month/day header, the owner label at the left, one dot per commit on the branch line (oldest
 * left, newest right, the canvas look of network.ts: 20px column spacing, 2px line, 4px dots),
 * and the commit message as the native SVG tooltip. Forks' branches are not drawn (see Forks).
 */
import { GitCommitIcon } from '@primer/octicons-react';
import { useApi } from '../../app/ApiContext';
import { commitPath, repoPath } from '../../app/paths';
import type { Commit } from '../../api/types';
import { firstLine, useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { repoBase } from '../../api/http';
import { TabAsync } from '../repo-tabs/Unavailable';
import styles from './Insights.module.css';

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const COL = 20;
const LEFT = 120;
const HEAD = 40;
const ROW = 30;

export function NetworkGraph({ owner, repo, branch, commits }: { owner: string; repo: string; branch: string; commits: Commit[] }) {
  const list = [...commits].reverse();
  const width = LEFT + Math.max(1, list.length) * COL + 40;
  const height = HEAD + ROW + 30;
  const y = HEAD + ROW / 2 + 4;
  let lastMonth = -1;
  return (
    <div className={`${styles.box} ${styles.networkGraph} mb-3`}>
      <div className="overflow-auto">
        <svg width={width} height={height} role="img" aria-label={`Network graph of the ${list.length} most recent commits on ${branch}`} style={{ display: 'block' }}>
          <rect x={0} y={0} width={width} height={HEAD} fill="var(--bgColor-muted)" />
          <line x1={0} x2={width} y1={HEAD} y2={HEAD} stroke="var(--borderColor-default)" />
          <rect x={0} y={0} width={LEFT} height={height} fill="var(--bgColor-muted)" />
          <line x1={LEFT} x2={LEFT} y1={0} y2={height} stroke="var(--borderColor-default)" />
          <text x={10} y={26} fill="var(--fgColor-muted)" fontSize="12" fontWeight="600">
            Owners
          </text>
          <text x={10} y={y} fill="var(--fgColor-default)" fontSize="12">
            {owner}
          </text>
          {list.map((c, i) => {
            const d = new Date(c.commit.author?.date ?? c.commit.committer?.date ?? 0);
            const x = LEFT + 20 + i * COL;
            const m = d.getMonth();
            const showMonth = m !== lastMonth;
            lastMonth = m;
            return (
              <g key={c.sha}>
                {showMonth ? (
                  <text x={x - 4} y={14} fill="var(--fgColor-default)" fontSize="11" fontWeight="600">
                    {MONTHS[m]}
                  </text>
                ) : null}
                <text x={x} y={32} fill="var(--fgColor-muted)" fontSize="10" textAnchor="middle">
                  {d.getDate()}
                </text>
              </g>
            );
          })}
          {list.length > 1 ? <line x1={LEFT + 20} x2={LEFT + 20 + (list.length - 1) * COL} y1={y - 4} y2={y - 4} stroke="var(--display-blue-scale-4)" strokeWidth={2} /> : null}
          {list.map((c, i) => (
            <a key={c.sha} href={`#${commitPath({ owner, repo }, c.sha)}`}>
              <circle cx={LEFT + 20 + i * COL} cy={y - 4} r={4} fill="var(--display-blue-scale-4)">
                <title>{`${c.sha.slice(0, 7)} ${firstLine(c.commit.message)}`}</title>
              </circle>
            </a>
          ))}
          {list.length ? (
            <text x={LEFT + 20 + (list.length - 1) * COL + 10} y={y} fill="var(--fgColor-muted)" fontSize="11">
              {branch}
            </text>
          ) : null}
        </svg>
      </div>
    </div>
  );
}

export function NetworkPage() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const state = useAsync(() => api.get<Commit[]>(`${repoBase(loc.owner, loc.repo)}/commits?sha=${encodeURIComponent(repo.default_branch)}&per_page=50`), [api, loc.owner, loc.repo, repo.default_branch]);
  return (
    <div>
      <div className="clearfix">
        <div className={`${styles.subhead} ${styles.subheadPlain}`}>
          <h2 className={styles.subheadHeading}>Network graph</h2>
        </div>
        <p className="color-fg-muted">Timeline of the most recent commits to this repository and its network ordered by most recently pushed to and updated daily.</p>
        <p className="color-fg-muted text-small">
          This server draws the default branch only; forks are listed on the <a href={`#${repoPath(loc)}/forks?view=tree`}>forks page</a>.
        </p>
      </div>
      <div className="mt-3">
        <TabAsync state={state} what="The network graph" icon={GitCommitIcon}>
          {(commits) => <NetworkGraph owner={loc.owner} repo={loc.repo} branch={repo.default_branch} commits={commits} />}
        </TabAsync>
      </div>
    </div>
  );
}
