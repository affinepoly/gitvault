/**
 * Forks (`/{owner}/{repo}/forks?period=&include=&sort_by=&page=&view=tree`). Server-rendered in
 * legacy, rebuilt with Primer React from /work/decoded/packages/forks/app/components/forks:
 * ForksHeaderComponent ("Switch to tree view" small muted link at the right, `h1` "Forks" f2
 * normal, Period / Repository type / Sort select menus), ForksListingComponent (BorderBox with
 * one ForkDetailComponent row per fork: 16px owner avatar + owner / name heading, then star,
 * fork, open issue counters and Created / Updated times), EmptyForksComponent (spacious
 * blankslate), and the tree view of app/views/network/members.html.erb (repository with its forks
 * under it, tree lines). Data: `GET /repos/{o}/{r}/forks?sort=stargazers&per_page=100` (first
 * page), filtered and sorted client-side (./forks.ts); 30 rows per page.
 */
import { IssueOpenedIcon, OrganizationIcon, PersonIcon, RepoForkedIcon, StarIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Link, Pagination, Text } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { useMemo } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { ownerPath, repoPath } from '../../app/paths';
import { listForks } from '../../api/insights';
import type { Repo } from '../../api/types';
import { useAsync } from '../../components/common';
import { useCurrentRepo } from '../../repos/RepoContext';
import { UserAvatar } from '../../shell/UserAvatar';
import { TabAsync } from '../repo-tabs/Unavailable';
import { applyForkControls, isActive, parseControls, PERIOD_OPTIONS, socialCount, SORT_OPTIONS, TYPE_DESCRIPTIONS, TYPE_OPTIONS, type ForkControls, type TypeOption } from './forks';
import styles from './Insights.module.css';

const PER_PAGE = 30;

function Controls({ c, set }: { c: ForkControls; set: (next: Partial<ForkControls>) => void }) {
  const typeLabel = c.include.length ? `${TYPE_OPTIONS[c.include[0] as TypeOption]}${c.include.length > 1 ? ` +${c.include.length - 1}` : ''}` : 'None';
  return (
    <div className={styles.controls}>
      <ActionMenu>
        <ActionMenu.Button>
          <span className="color-fg-muted text-normal">Period:</span> <span className="text-semibold">{PERIOD_OPTIONS[c.period]}</span>
        </ActionMenu.Button>
        <ActionMenu.Overlay width="medium">
          <ActionList selectionVariant="single">
            <ActionList.Group>
              <ActionList.GroupHeading as="h2">Filter by period</ActionList.GroupHeading>
              {(Object.keys(PERIOD_OPTIONS) as Array<keyof typeof PERIOD_OPTIONS>).map((p) => (
                <ActionList.Item key={p} selected={c.period === p} onSelect={() => set({ period: p })}>
                  {PERIOD_OPTIONS[p]}
                </ActionList.Item>
              ))}
            </ActionList.Group>
          </ActionList>
          <p className="px-3 pb-3 text-small color-fg-muted">Any repository that has not been created or updated during this period will be excluded.</p>
        </ActionMenu.Overlay>
      </ActionMenu>
      <ActionMenu>
        <ActionMenu.Button>
          <span className="color-fg-muted text-normal">Repository type:</span> <span className="text-semibold">{typeLabel}</span>
        </ActionMenu.Button>
        <ActionMenu.Overlay width="medium">
          <ActionList selectionVariant="multiple">
            <ActionList.Group>
              <ActionList.GroupHeading as="h2">Filter by repository type</ActionList.GroupHeading>
              {(Object.keys(TYPE_OPTIONS) as TypeOption[]).map((t) => (
                <ActionList.Item key={t} selected={c.include.includes(t)} onSelect={() => set({ include: c.include.includes(t) ? c.include.filter((x) => x !== t) : [...c.include, t] })}>
                  {TYPE_OPTIONS[t]}
                  <ActionList.Description variant="block">{TYPE_DESCRIPTIONS[t]}</ActionList.Description>
                </ActionList.Item>
              ))}
            </ActionList.Group>
          </ActionList>
        </ActionMenu.Overlay>
      </ActionMenu>
      <ActionMenu>
        <ActionMenu.Button>
          <span className="color-fg-muted text-normal">Sort:</span> <span className="text-semibold">{SORT_OPTIONS[c.sort]}</span>
        </ActionMenu.Button>
        <ActionMenu.Overlay width="small">
          <ActionList selectionVariant="single">
            <ActionList.Group>
              <ActionList.GroupHeading as="h2">Sort by</ActionList.GroupHeading>
              {(Object.keys(SORT_OPTIONS) as Array<keyof typeof SORT_OPTIONS>).map((s) => (
                <ActionList.Item key={s} selected={c.sort === s} onSelect={() => set({ sort: s })}>
                  {SORT_OPTIONS[s]}
                </ActionList.Item>
              ))}
            </ActionList.Group>
          </ActionList>
        </ActionMenu.Overlay>
      </ActionMenu>
    </div>
  );
}

function ForkDetail({ fork }: { fork: Repo }) {
  const loc = { owner: fork.owner.login, repo: fork.name };
  const base = `${repoPath(loc)}`;
  const updated = isActive(fork) ? fork.pushed_at : null;
  const counter = (icon: React.ReactNode, value: number, href: string, label: string) => (
    <div className={styles.forkDetail}>
      <Link href={href} muted aria-label={`${value} ${label}`}>
        {icon} {socialCount(value)}
      </Link>
    </div>
  );
  return (
    <div>
      <h2 className={styles.forkHeading}>
        <Link href={`${ownerPath(fork.owner.login)}`} className="no-underline">
          <span className="mr-1 d-inline-flex" style={{ verticalAlign: "-2px" }}>
            <UserAvatar login={fork.owner.login} src={fork.owner.avatar_url} size={16} />
          </span>
          <Text>{fork.owner.login}</Text>
        </Link>{' '}
        <span className="color-fg-muted">/</span>{' '}
        <Link href={base} className="no-underline">
          {fork.name}
        </Link>
      </h2>
      <div className={`${styles.forkDetails} mt-2`}>
        {counter(<StarIcon />, fork.stargazers_count ?? 0, `${base}/stargazers`, 'stars')}
        {counter(<RepoForkedIcon />, fork.forks_count ?? 0, `${base}/forks`, 'forks')}
        {counter(<IssueOpenedIcon />, fork.open_issues_count ?? 0, `${base}/issues`, 'open issues')}
        {fork.created_at ? (
          <div className={styles.forkDetail}>
            Created <RelativeTime datetime={fork.created_at} tense="past" />
          </div>
        ) : null}
        <div className={styles.forkDetail}>
          {updated ? (
            <>
              Updated <RelativeTime datetime={updated} tense="past" />
            </>
          ) : (
            'Never updated'
          )}
        </div>
      </div>
    </div>
  );
}

function EmptyForks({ rootHasNoForks, reset }: { rootHasNoForks: boolean; reset: () => void }) {
  return (
    <Blankslate spacious>
      <Blankslate.Visual>
        <RepoForkedIcon size="medium" />
      </Blankslate.Visual>
      <Blankslate.Heading as="h2">{rootHasNoForks ? 'No one has forked this repository yet' : 'No forked repositories found'}</Blankslate.Heading>
      <Blankslate.Description>
        {rootHasNoForks ? (
          <>Forks are a great way to contribute to a repository. After forking a repository, you can send the original author a pull request.</>
        ) : (
          <>
            Try changing your filters, or search for{' '}
            <Link inline as="button" onClick={reset}>
              active forked repositories
            </Link>
            .
          </>
        )}
      </Blankslate.Description>
    </Blankslate>
  );
}

const TreeLine = ({ kind }: { kind: 'i' | 'l' | 't' | 'b' }) => (
  <svg className={styles.treeLine} viewBox="0 0 24 26" aria-hidden="true">
    {kind === 'i' || kind === 't' ? <line x1="11.5" y1="0" x2="11.5" y2="26" stroke="currentColor" /> : null}
    {kind === 'l' ? <line x1="11.5" y1="0" x2="11.5" y2="13" stroke="currentColor" /> : null}
    {kind === 'l' || kind === 't' ? <line x1="11.5" y1="13.5" x2="24" y2="13.5" stroke="currentColor" /> : null}
  </svg>
);

function ForkTree({ root, forks }: { root: Repo; forks: Repo[] }) {
  const row = (r: Repo, line: 'l' | 't' | null, current: boolean) => (
    <div key={r.full_name} className={styles.treeRow}>
      {line ? <TreeLine kind={line} /> : null}
      {r.owner.type === 'Organization' ? <OrganizationIcon /> : <PersonIcon />}
      <Link href={`${ownerPath(r.owner.login)}`} muted={current}>
        {r.owner.login}
      </Link>
      <span className="color-fg-muted">/</span>
      <Link href={`${repoPath({ owner: r.owner.login, repo: r.name })}`} muted={current}>
        {r.name}
      </Link>
    </div>
  );
  return (
    <div className={`${styles.tree} mt-3`}>
      {row(root, null, true)}
      {forks.map((f, i) => row(f, i === forks.length - 1 ? 'l' : 't', false))}
    </div>
  );
}

export function ForksPage() {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const [params, setParams] = useSearchParams();
  const controls = parseControls(params);
  const tree = params.get('view') === 'tree';
  const page = Math.max(1, Number(params.get('page') ?? 1) || 1);
  const state = useAsync(() => listForks(api, loc.owner, loc.repo, { sort: 'stargazers', per_page: 100 }), [api, loc.owner, loc.repo]);
  const all = state.status === 'ok' ? state.data.items : [];
  const shown = useMemo(() => applyForkControls(all, controls), [all, controls.period, controls.sort, controls.include.join(',')]);

  const update = (next: Record<string, string | null>) =>
    setParams((prev) => {
      const p = new URLSearchParams(prev);
      for (const [k, v] of Object.entries(next)) if (v === null) p.delete(k);
      else p.set(k, v);
      return p;
    });
  const set = (next: Partial<ForkControls>) => {
    const c = { ...controls, ...next };
    update({ period: c.period, include: c.include.join(','), sort_by: c.sort, page: null });
  };

  return (
    <div>
      <div className="text-right">
        <Link as="button" muted className="text-small" onClick={() => update({ view: tree ? null : 'tree', page: null })}>
          {tree ? 'Switch to list view' : 'Switch to tree view'}
        </Link>
      </div>
      <div className="d-flex flex-column flex-lg-row flex-lg-items-center mt-2">
        <h1 className="f2 text-normal d-inline-block">Forks</h1>
        <div className="flex-1" />
        {!tree && all.length > 0 ? <Controls c={controls} set={set} /> : null}
      </div>
      <TabAsync state={state} what="The forks list" icon={RepoForkedIcon}>
        {() =>
          tree ? (
            all.length ? <ForkTree root={repo as Repo} forks={all} /> : <EmptyForks rootHasNoForks reset={() => set({})} />
          ) : shown.length === 0 ? (
            <EmptyForks rootHasNoForks={all.length === 0} reset={() => update({ period: null, include: null, sort_by: null, page: null })} />
          ) : (
            <>
              <ul className={`${styles.box} mt-3`}>
                {shown.slice((page - 1) * PER_PAGE, page * PER_PAGE).map((f) => (
                  <li key={f.id} className={styles.boxRow}>
                    <ForkDetail fork={f} />
                  </li>
                ))}
              </ul>
              {shown.length > PER_PAGE ? (
                <div className="text-center mt-4">
                  <Pagination
                    pageCount={Math.ceil(shown.length / PER_PAGE)}
                    currentPage={page}
                    onPageChange={(e, p) => {
                      e.preventDefault();
                      update({ page: String(p) });
                    }}
                  />
                </div>
              ) : null}
            </>
          )
        }
      </TabAsync>
    </div>
  );
}
