/**
 * Notifications inbox (`/notifications?query=`). Legacy renders it on the
 * server (notifications/index, `notifications-list-item` partials; the list
 * item CSS survived in bundles/notifications/list-item.scss), so this page
 * reproduces that layout with Primer React and CSS modules:
 *
 * - sidebar: Inbox / Saved / Done, default filters (Assigned, Participating,
 *   Mentioned, Team mentioned, Review requested) and per-repository counts;
 * - toolbar: filter input with the legacy query syntax (`is:unread`,
 *   `reason:`, `repo:`, `org:`, `is:issue|pr|release|commit`), All / Unread
 *   switch and Group by (date or repository);
 * - list: select all with bulk Mark as read / Done, per-group "mark all as
 *   read", rows with unread dot, subject icon, title, `repo #n`, reason and
 *   time; hover actions Done, Unsubscribe and Mark as read.
 *
 * With a `repo:` filter the imported legacy NotificationsSubscriptionsMenu
 * (watch settings) is shown in the toolbar.
 */
import {
  BellIcon,
  BellSlashIcon,
  BookmarkIcon,
  CheckIcon,
  CommentDiscussionIcon,
  GitCommitIcon,
  GitPullRequestIcon,
  InboxIcon,
  IssueOpenedIcon,
  MentionIcon,
  PeopleIcon,
  PersonIcon,
  ReadIcon,
  SearchIcon,
  TagIcon,
  type Icon,
} from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, Checkbox, IconButton, Label, NavList, SegmentedControl, Spinner, TextInput } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';

import {
  deleteThreadSubscription,
  markRepoRead,
  markThreadDone,
  markThreadRead,
  notifications,
  repoSubscription,
  setThreadSubscription,
  type RepoSubscription,
  type Thread,
} from '../../api/notifications';
import { useApi } from '../../app/ApiContext';
import { ErrorBox } from '../../components/common';
import { NotificationsSubscriptionsMenu } from '../../legacy/notifications-subscriptions-menu/NotificationsSubscriptionsMenu';
import { GitVaultAvatar } from '../../legacy/shims/avatar';
import { repositoryPath } from '../../legacy/shims/paths';
import { useShellHeader, type ShellHeader } from '../../shell/ShellContext';
import styles from './NotificationsPage.module.css';
import { dateBucket, groupByRepository, matches, parseQuery, reasonLabel, subjectHref, subjectNumber } from './thread-utils';

const DEFAULT_FILTERS: { id: string; label: string; query: string; icon: Icon }[] = [
  { id: 'assigned', label: 'Assigned', query: 'reason:assign', icon: PersonIcon },
  { id: 'participating', label: 'Participating', query: 'reason:participating', icon: CommentDiscussionIcon },
  { id: 'mentioned', label: 'Mentioned', query: 'reason:mention', icon: MentionIcon },
  { id: 'team-mentioned', label: 'Team mentioned', query: 'reason:team-mention', icon: PeopleIcon },
  { id: 'review-requested', label: 'Review requested', query: 'reason:review-requested', icon: GitPullRequestIcon },
];

/** Reasons that count as "participating" (the REST `participating=true` set). */
const PARTICIPATING = ['assign', 'author', 'comment', 'mention', 'review_requested', 'state_change', 'team_mention', 'manual'];

function subjectIcon(t: Thread): { icon: Icon; className: string } {
  switch (t.subject.type) {
    case 'PullRequest':
      return { icon: GitPullRequestIcon, className: styles.iconOpen! };
    case 'Issue':
      return { icon: IssueOpenedIcon, className: styles.iconOpen! };
    case 'Release':
      return { icon: TagIcon, className: styles.iconMuted! };
    case 'Commit':
      return { icon: GitCommitIcon, className: styles.iconMuted! };
    case 'Discussion':
      return { icon: CommentDiscussionIcon, className: styles.iconMuted! };
    default:
      return { icon: BellIcon, className: styles.iconMuted! };
  }
}

type GroupBy = 'date' | 'repository';

export function NotificationsPage() {
  const { api } = useApi();
  const [params, setParams] = useSearchParams();
  const query = params.get('query') ?? '';
  const [draft, setDraft] = useState(query);
  useEffect(() => setDraft(query), [query]);
  const [groupBy, setGroupBy] = useState<GroupBy>(() => (localStorage.getItem('notifications.groupBy') === 'date' ? 'date' : 'repository'));
  const [threads, setThreads] = useState<Thread[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [done, setDone] = useState<Thread[]>([]);
  const view = params.get('view') === 'done' ? 'done' : 'inbox';

  const header = useMemo<ShellHeader>(() => ({ crumbs: [{ label: 'Notifications', href: '/notifications' }] }), []);
  useShellHeader(header);
  document.title = 'Notifications · GitVault';

  const load = useCallback(() => {
    setError(null);
    notifications(api, { all: true, per_page: 50 }).then(setThreads, (e: unknown) => {
      setError(e);
      setThreads([]);
    });
  }, [api]);
  useEffect(load, [load]);

  const setQuery = (q: string, extra: Record<string, string | null> = {}) => {
    const next = new URLSearchParams(params);
    if (q.trim()) next.set('query', q.trim());
    else next.delete('query');
    for (const [k, v] of Object.entries(extra)) {
      if (v === null) next.delete(k);
      else next.set(k, v);
    }
    setParams(next);
    setSelected(new Set());
  };

  const parsed = useMemo(() => parseQuery(query.replace(/reason:participating/g, '')), [query]);
  const participatingOnly = /reason:participating/.test(query);
  const source = view === 'done' ? done : (threads ?? []);
  const visible = source.filter((t) => matches(t, parsed) && (!participatingOnly || PARTICIPATING.includes(t.reason)));
  const unreadOnly = parsed.unread === true;
  const repoFilter = parsed.repos.length === 1 ? parsed.repos[0]! : null;

  // Writes are optimistic: the row changes at once, a failure reloads the list.
  const fail = (e: unknown) => {
    setError(e);
    load();
  };
  const markRead = (ids: string[]) => {
    setThreads((ts) => ts?.map((t) => (ids.includes(t.id) ? { ...t, unread: false, last_read_at: new Date().toISOString() } : t)) ?? ts);
    Promise.all(ids.map((id) => markThreadRead(api, id))).catch(fail);
  };
  const markDone = (ids: string[]) => {
    setDone((d) => [...(threads ?? []).filter((t) => ids.includes(t.id)).map((t) => ({ ...t, unread: false })), ...d]);
    setThreads((ts) => ts?.filter((t) => !ids.includes(t.id)) ?? ts);
    setSelected(new Set());
    Promise.all(ids.map((id) => markThreadDone(api, id))).catch(fail);
  };
  const unsubscribe = (t: Thread) => {
    markDone([t.id]);
    setThreadSubscription(api, t.id, true).catch(() => deleteThreadSubscription(api, t.id).catch(fail));
  };
  const markGroupRead = (owner: string, repo: string, ids: string[]) => {
    setThreads((ts) => ts?.map((t) => (ids.includes(t.id) ? { ...t, unread: false } : t)) ?? ts);
    markRepoRead(api, owner, repo).catch(fail);
  };

  const counts = useMemo(() => {
    const byRepo = new Map<string, number>();
    for (const t of threads ?? []) if (t.unread) byRepo.set(t.repository.full_name, (byRepo.get(t.repository.full_name) ?? 0) + 1);
    return { unread: (threads ?? []).filter((t) => t.unread).length, byRepo };
  }, [threads]);
  const repos = useMemo(() => [...new Map((threads ?? []).map((t) => [t.repository.full_name, t.repository])).values()], [threads]);

  const allSelected = visible.length > 0 && visible.every((t) => selected.has(t.id));
  const toggle = (id: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  const groups =
    groupBy === 'repository'
      ? groupByRepository(visible).map((g) => ({ key: g.repo.full_name, repo: g.repo as Thread['repository'] | null, title: g.repo.full_name, threads: g.threads }))
      : [...visible.reduce((m, t) => m.set(dateBucket(t.updated_at), [...(m.get(dateBucket(t.updated_at)) ?? []), t]), new Map<string, Thread[]>())].map(([k, ts]) => ({ key: k, repo: null, title: k, threads: ts }));

  return (
    <div className={styles.page}>
      <nav className={styles.sidebar} aria-label="Notifications">
        <NavList>
          <NavList.Item href="/notifications" aria-current={view === 'inbox' && !query ? 'page' : undefined} onClick={(e) => (e.preventDefault(), setQuery('', { view: null }))}>
            <NavList.LeadingVisual>
              <InboxIcon />
            </NavList.LeadingVisual>
            Inbox
            {counts.unread ? <NavList.TrailingVisual>{counts.unread}</NavList.TrailingVisual> : null}
          </NavList.Item>
          <NavList.Item aria-disabled="true" href="/notifications?query=is:saved" onClick={(e) => e.preventDefault()}>
            <NavList.LeadingVisual>
              <BookmarkIcon />
            </NavList.LeadingVisual>
            Saved
          </NavList.Item>
          <NavList.Item href="/notifications?view=done" aria-current={view === 'done' ? 'page' : undefined} onClick={(e) => (e.preventDefault(), setQuery('', { view: 'done' }))}>
            <NavList.LeadingVisual>
              <CheckIcon />
            </NavList.LeadingVisual>
            Done
          </NavList.Item>
          <NavList.Group title="Filters">
            {DEFAULT_FILTERS.map((f) => (
              <NavList.Item key={f.id} href={`/notifications?query=${encodeURIComponent(f.query)}`} aria-current={query === f.query ? 'page' : undefined} onClick={(e) => (e.preventDefault(), setQuery(f.query, { view: null }))}>
                <NavList.LeadingVisual>
                  <f.icon />
                </NavList.LeadingVisual>
                {f.label}
              </NavList.Item>
            ))}
          </NavList.Group>
          {repos.length ? (
            <NavList.Group title="Repositories">
              {repos.map((r) => (
                <NavList.Item
                  key={r.id}
                  href={`/notifications?query=${encodeURIComponent(`repo:${r.full_name}`)}`}
                  aria-current={repoFilter === r.full_name.toLowerCase() ? 'page' : undefined}
                  onClick={(e) => (e.preventDefault(), setQuery(`repo:${r.full_name}`, { view: null }))}
                >
                  <NavList.LeadingVisual>
                    <GitVaultAvatar src={r.owner.avatar_url} size={16} square={r.owner.type === 'Organization'} alt="" />
                  </NavList.LeadingVisual>
                  {r.full_name}
                  {counts.byRepo.get(r.full_name) ? <NavList.TrailingVisual>{counts.byRepo.get(r.full_name)}</NavList.TrailingVisual> : null}
                </NavList.Item>
              ))}
            </NavList.Group>
          ) : null}
        </NavList>
      </nav>

      <div className={styles.main}>
        <div className={styles.toolbar}>
          <SegmentedControl aria-label="Show" size="small" onChange={(i) => setQuery(i === 1 ? `is:unread ${query.replace(/\bis:(un)?read\b/g, '')}` : query.replace(/\bis:(un)?read\b/g, ''))}>
            <SegmentedControl.Button selected={!unreadOnly}>All</SegmentedControl.Button>
            <SegmentedControl.Button selected={unreadOnly}>Unread</SegmentedControl.Button>
          </SegmentedControl>
          <form
            className={styles.filter}
            role="search"
            onSubmit={(e) => {
              e.preventDefault();
              setQuery(draft);
            }}
          >
            <TextInput block leadingVisual={SearchIcon} aria-label="Filter notifications" placeholder="Filter notifications" value={draft} onChange={(e) => setDraft(e.target.value)} />
          </form>
          <ActionMenu>
            <ActionMenu.Button size="small">
              <span className={styles.muted}>Group by: </span>
              {groupBy === 'date' ? 'Date' : 'Repository'}
            </ActionMenu.Button>
            <ActionMenu.Overlay width="small">
              <ActionList selectionVariant="single" aria-label="Group by">
                {(['date', 'repository'] as const).map((g) => (
                  <ActionList.Item
                    key={g}
                    selected={groupBy === g}
                    onSelect={() => {
                      setGroupBy(g);
                      localStorage.setItem('notifications.groupBy', g);
                    }}
                  >
                    {g === 'date' ? 'Date' : 'Repository'}
                  </ActionList.Item>
                ))}
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
          {repoFilter ? <RepoWatchMenu fullName={repos.find((r) => r.full_name.toLowerCase() === repoFilter)?.full_name ?? repoFilter} watchers={repos.find((r) => r.full_name.toLowerCase() === repoFilter)?.watchers_count ?? 0} /> : null}
        </div>

        {error ? <ErrorBox error={error} /> : null}

        {threads === null ? (
          <div className={styles.loading}>
            <Spinner />
          </div>
        ) : visible.length === 0 ? (
          <div className={styles.box}>
            <Blankslate spacious>
              <Blankslate.Visual>
                <InboxIcon size={24} />
              </Blankslate.Visual>
              <Blankslate.Heading>{query ? 'No notifications match this filter' : view === 'done' ? 'Nothing marked as done' : 'All caught up!'}</Blankslate.Heading>
              <Blankslate.Description>{query ? 'Try a different filter.' : 'Take a break, write some code, do what you do best.'}</Blankslate.Description>
            </Blankslate>
          </div>
        ) : (
          <div className={styles.box}>
            <div className={styles.listHeader}>
              <Checkbox
                aria-label="Select all"
                checked={allSelected}
                indeterminate={!allSelected && visible.some((t) => selected.has(t.id))}
                onChange={() => setSelected(allSelected ? new Set() : new Set(visible.map((t) => t.id)))}
              />
              {selected.size ? (
                <div className={styles.bulk}>
                  <span className={styles.muted}>{selected.size} selected</span>
                  <Button size="small" leadingVisual={ReadIcon} onClick={() => markRead([...selected])}>
                    Mark as read
                  </Button>
                  {view === 'inbox' ? (
                    <Button size="small" leadingVisual={CheckIcon} onClick={() => markDone([...selected])}>
                      Done
                    </Button>
                  ) : null}
                </div>
              ) : (
                <span className={styles.headerText}>Select all</span>
              )}
              <span className={styles.headerCount}>
                1-{visible.length} of {visible.length}
              </span>
            </div>
            {groups.map((g) => (
              <section key={g.key} aria-label={g.title}>
                <div className={styles.groupHeader}>
                  {g.repo ? (
                    <>
                      <GitVaultAvatar src={g.repo.owner.avatar_url} size={16} square={g.repo.owner?.type === 'Organization'} alt="" />
                      <a className={styles.groupTitle} href={repositoryPath({ owner: g.repo.owner.login, repo: g.repo.name })}>
                        {g.repo.full_name}
                      </a>
                      {view === 'inbox' && g.threads.some((t) => t.unread) ? (
                        <IconButton
                          className={styles.groupAction}
                          size="small"
                          variant="invisible"
                          icon={ReadIcon}
                          aria-label={`Mark all ${g.repo.full_name} notifications as read`}
                          onClick={() => markGroupRead(g.repo!.owner.login, g.repo!.name, g.threads.map((t) => t.id))}
                        />
                      ) : null}
                    </>
                  ) : (
                    <span className={styles.groupTitle}>{g.title}</span>
                  )}
                </div>
                <ul className={styles.list}>
                  {g.threads.map((t) => (
                    <NotificationRow
                      key={t.id}
                      thread={t}
                      showRepo={groupBy === 'date'}
                      selected={selected.has(t.id)}
                      onToggle={() => toggle(t.id)}
                      onOpen={() => t.unread && markRead([t.id])}
                      onRead={view === 'inbox' ? () => markRead([t.id]) : undefined}
                      onDone={view === 'inbox' ? () => markDone([t.id]) : undefined}
                      onUnsubscribe={view === 'inbox' ? () => unsubscribe(t) : undefined}
                    />
                  ))}
                </ul>
              </section>
            ))}
          </div>
        )}
        <p className={styles.tip}>
          <strong>ProTip!</strong> Filter with <code>is:unread</code>, <code>reason:mention</code>, <code>repo:owner/name</code> or <code>is:pr</code>.
        </p>
      </div>
    </div>
  );
}

function NotificationRow({
  thread: t,
  showRepo,
  selected,
  onToggle,
  onOpen,
  onRead,
  onDone,
  onUnsubscribe,
}: {
  thread: Thread;
  showRepo: boolean;
  selected: boolean;
  onToggle: () => void;
  onOpen: () => void;
  onRead?: () => void;
  onDone?: () => void;
  onUnsubscribe?: () => void;
}) {
  const { icon: SubjectIcon, className: iconClass } = subjectIcon(t);
  const n = subjectNumber(t);
  return (
    <li className={`${styles.row} ${t.unread ? styles.unread : styles.read}`}>
      <Checkbox aria-label={`Select ${t.subject.title}`} checked={selected} onChange={onToggle} className={styles.rowCheck} />
      <span className={styles.dot} aria-label={t.unread ? 'Unread' : undefined} />
      <SubjectIcon className={`${styles.subjectIcon} ${iconClass}`} />
      <a className={styles.rowLink} href={subjectHref(t)} onClick={onOpen}>
        <span className={styles.rowRepo}>
          {showRepo ? t.repository.full_name : t.repository.name}
          {n ? ` #${n}` : ''}
        </span>
        <span className={styles.rowTitle}>{t.subject.title}</span>
      </a>
      <span className={styles.rowMeta}>
        <Label variant="secondary" className={styles.reason}>
          {reasonLabel(t.reason)}
        </Label>
        <RelativeTime className={styles.time} date={new Date(t.updated_at)} />
      </span>
      <span className={styles.actions}>
        {onDone ? <IconButton size="small" variant="invisible" icon={CheckIcon} aria-label="Done" onClick={onDone} /> : null}
        {onUnsubscribe ? <IconButton size="small" variant="invisible" icon={BellSlashIcon} aria-label="Unsubscribe" onClick={onUnsubscribe} /> : null}
        {onRead && t.unread ? <IconButton size="small" variant="invisible" icon={ReadIcon} aria-label="Mark as read" onClick={onRead} /> : null}
      </span>
    </li>
  );
}

/** Legacy watch menu for the filtered repository (subscription from `GET /repos/{o}/{r}/subscription`). */
function RepoWatchMenu({ fullName, watchers }: { fullName: string; watchers: number }) {
  const { api } = useApi();
  const [state, setState] = useState<{ sub: RepoSubscription | null } | null>(null);
  useEffect(() => {
    const [owner = '', repo = ''] = fullName.split('/');
    let live = true;
    setState(null);
    repoSubscription(api, owner, repo).then(
      (sub) => live && setState({ sub }),
      () => live && setState({ sub: null }),
    );
    return () => {
      live = false;
    };
  }, [api, fullName]);
  if (!state) return null;
  const type = state.sub?.ignored ? 'ignoring' : state.sub?.subscribed ? 'watching' : 'none';
  return (
    <span className={styles.watch}>
      <NotificationsSubscriptionsMenu
        key={`${fullName}:${type}`}
        repositoryName={fullName}
        watchersCount={watchers}
        subscriptionType={type}
        subscribableThreadTypes={[
          { name: 'Issue', enabled: true, subscribed: false },
          { name: 'PullRequest', enabled: true, subscribed: false },
          { name: 'Release', enabled: true, subscribed: false },
          { name: 'Discussion', enabled: false, subscribed: false },
          { name: 'SecurityAlert', enabled: true, subscribed: false },
        ]}
        showLabelSubscriptions
        subscribedLabels={[]}
      />
    </span>
  );
}

