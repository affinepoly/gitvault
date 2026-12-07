/*
 * Compare page, following the legacy server-rendered compare view: "Comparing changes" heading,
 * range editor (base / compare ref pickers with the merge status), summary numbers, commits
 * grouped by day in the legacy commits-list look (packages/commits CommitGroup / TimelineRow /
 * CommitRow structure; rows are plain markup, see below), then the changed files: the legacy diff file tree with its
 * filter on the left when there are several files, and per file the legacy DiffFileHeader over the
 * legacy unified DiffLines table (src/legacy/diff-*). Mergeability is only known for
 * fast-forwards (behind_by = 0); "Viewed" is a local, unsaved toggle that collapses the file.
 */
import { num, str, validCommits } from '../api/shape';
import { CommentIcon, FileDiffIcon, GitCommitIcon, GitCompareIcon, ArrowLeftIcon, CheckIcon, PeopleIcon, FileDirectoryIcon } from '@primer/octicons-react';
import { Checkbox, IconButton, LinkButton, Link as PrimerLink, Timeline, Tooltip } from '@primer/react';
import { RelativeTime } from '../components/RelativeTime';
import { clsx } from 'clsx';
import { useCallback, useId, useMemo, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import type { Commit, Comparison, FileChange } from '../api';
import { useApi } from '../app/ApiContext';
import { commitPath, comparePath, parseCompareSpec, treePath, type RepoLoc } from '../app/paths';
import { Async, firstLine, plural, useAsync } from '../components/common';
import { CopyToClipboardIconButton } from '../legacy/diff-file-header/CopyToClipboardIconButton';
import { DiffFileHeader } from '../legacy/diff-file-header/DiffFileHeader';
import type { Patch } from '../legacy/diff-file-helpers/diff-file-helpers';
import { DiffFileTree } from '../legacy/diff-file-tree/DiffFileTree';
import { getFileExtension, getFileExtensionCounts, type DiffDelta } from '../legacy/diff-file-tree/diff-file-tree-helpers';
import { FileFilterShared } from '../legacy/diff-file-tree/FileFilter';
import { DiffLines, diffTableStyles, type DiffEntryData } from '../legacy/diff-lines/DiffLines';
import { parsePatch } from '../legacy/diff-lines/parse-patch';
import { RefSelector } from '../legacy/ref-selector/RefSelector';
import { loadRefs, type RepoRefs } from '../repos/use-refs';
import { useCurrentRepo } from '../repos/RepoContext';
import { UserAvatar } from '../shell/UserAvatar';

export function CompareView() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const spec = parseCompareSpec(useParams()['*']);
  const base = spec.base || repo.default_branch;
  const head = spec.head || '';
  const state = useAsync<{ refs: RepoRefs; cmp: Comparison | null }>(async () => {
    const [refs, cmp] = await Promise.all([loadRefs(api, loc), head ? api.compare(loc, base, head) : Promise.resolve(null)]);
    return { refs, cmp };
  }, [api, loc, base, head]);

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <div className="mb-3">
        <h1 className="f2 text-normal mb-1">Comparing changes</h1>
        <p className="color-fg-muted mb-0">
          Choose two branches to see what’s changed or to compare tags and commits.
        </p>
      </div>
      <Async state={state} label="Loading comparison…">
        {({ refs, cmp }) => (
          <>
            <RangeEditor loc={loc} refs={refs} defaultBranch={repo.default_branch} base={base} head={head} cmp={cmp} />
            {!cmp ? (
              <Blankslate>
                <h3 className="mb-1">Compare changes across branches, commits and tags</h3>
                <p className="color-fg-muted mb-0">Choose a compare branch above to see what changed.</p>
              </Blankslate>
            ) : cmp.ahead_by === 0 ? (
              <Blankslate>
                <h3 className="mb-1">There isn’t anything to compare.</h3>
                <p className="color-fg-muted mb-0">
                  {cmp.behind_by === 0 ? (
                    <>
                      <strong>{base}</strong> and <strong>{head}</strong> are identical.
                    </>
                  ) : (
                    <>
                      <strong>{base}</strong> is up to date with all commits from <strong>{head}</strong>. Try switching the base for your comparison.
                    </>
                  )}
                </p>
              </Blankslate>
            ) : (
              <CompareResult loc={loc} cmp={cmp} />
            )}
          </>
        )}
      </Async>
    </div>
  );
}

function Blankslate({ children }: { children: React.ReactNode }) {
  return (
    <div className="border rounded-2 mt-3 py-6 px-3 text-center">
      <GitCompareIcon size={24} className="color-fg-muted mb-2" />
      {children}
    </div>
  );
}

/* ---------------------------------------------------------------- range editor */

function RangeEditor({ loc, refs, defaultBranch, base, head, cmp }: { loc: RepoLoc; refs: RepoRefs; defaultBranch: string; base: string; head: string; cmp: Comparison | null }) {
  const refType = (r: string) => (refs.tags.some((t) => t.name === r) && !refs.branches.some((b) => b.name === r) ? 'tag' : 'branch');
  const headShown = head || base;
  return (
    <div className="d-flex flex-items-center flex-wrap border rounded-2 p-2 bgColor-muted" style={{ gap: 'var(--base-size-8)' }} role="group" aria-label="Choose refs to compare">
      <GitCompareIcon className="color-fg-muted mx-1" />
      <span className="d-inline-flex flex-items-center" style={{ gap: 'var(--base-size-4)' }}>
        <span className="color-fg-muted f6">base:</span>
        <RefSelector
          currentCommitish={base}
          defaultBranch={defaultBranch}
          refs={refs}
          selectedRefType={refType(base)}
          getHref={(r) => comparePath(loc, r, headShown)}
          size="small"
          idEnding="compare-base"
        />
      </span>
      <ArrowLeftIcon className="color-fg-muted" aria-label="merges into from" />
      <span className="d-inline-flex flex-items-center" style={{ gap: 'var(--base-size-4)' }}>
        <span className="color-fg-muted f6">compare:</span>
        <RefSelector
          currentCommitish={headShown}
          defaultBranch={defaultBranch}
          refs={refs}
          selectedRefType={refType(headShown)}
          getHref={(r) => comparePath(loc, base, r)}
          size="small"
          idEnding="compare-head"
        />
      </span>
      {cmp ? <MergeStatus cmp={cmp} /> : null}
    </div>
  );
}

function MergeStatus({ cmp }: { cmp: Comparison }) {
  let content: React.ReactNode;
  if (cmp.ahead_by === 0 && cmp.behind_by === 0) {
    content = <span className="color-fg-muted">These branches are identical.</span>;
  } else if (cmp.ahead_by === 0) {
    content = <span className="color-fg-muted">Nothing to merge: the compare ref has no new commits.</span>;
  } else if (cmp.behind_by === 0) {
    content = (
      <>
        <span className="color-fg-success text-bold">
          <CheckIcon /> Able to merge.
        </span>{' '}
        <span className="color-fg-muted">These branches can be automatically merged.</span>
      </>
    );
  } else {
    content = (
      <span className="color-fg-muted">
        Diverged: {plural(cmp.ahead_by, 'commit')} ahead, {plural(cmp.behind_by, 'commit')} behind. Not checked for conflicts.
      </span>
    );
  }
  return (
    <span className="ml-1 f6" role="status">
      {content}
    </span>
  );
}

/* ---------------------------------------------------------------- result */

function CompareResult({ loc, cmp }: { loc: RepoLoc; cmp: Comparison }) {
  const files = useMemo(() => cmp.files ?? [], [cmp.files]);
  const commits = useMemo(() => validCommits(cmp.commits), [cmp.commits]);
  const contributors = useMemo(() => new Set(commits.map((c) => c.author?.login ?? c.commit.author.email)).size, [commits]);
  const commentCount = commits.reduce((n, c) => n + num(c.commit.comment_count), 0);

  return (
    <>
      <div className="border rounded-2 mt-3 mb-3">
        <ul className="d-flex flex-wrap list-style-none" aria-label="Comparison summary">
          <SummaryItem icon={<GitCommitIcon />} count={cmp.total_commits} label={cmp.total_commits === 1 ? 'commit' : 'commits'} />
          <SummaryItem icon={<FileDiffIcon />} count={files.length} label={files.length === 1 ? 'file changed' : 'files changed'} />
          <SummaryItem icon={<CommentIcon />} count={commentCount} label={commentCount === 1 ? 'commit comment' : 'commit comments'} />
          <SummaryItem icon={<PeopleIcon />} count={contributors} label={contributors === 1 ? 'contributor' : 'contributors'} last />
        </ul>
      </div>
      <CommitGroups loc={loc} commits={commits} />
      <ChangedFiles files={files} />
    </>
  );
}

function SummaryItem({ icon, count, label, last }: { icon: React.ReactNode; count: number; label: string; last?: boolean }) {
  return (
    <li className={clsx('flex-1 text-center py-2 px-3 color-fg-muted', !last && 'border-right')} style={{ minWidth: 160 }}>
      <span className="mr-1">{icon}</span>
      <span className="text-bold color-fg-default">{count.toLocaleString()}</span> {label}
    </li>
  );
}

/* ---------------------------------------------------------------- commits (legacy packages/commits look)
 * CommitGroup / TimelineRow / CommitRow markup from packages/commits/components/Commits. The legacy rows
 * sit on the list-view ListItem grid; our Lightning CSS build scopes `grid-area` names per CSS module,
 * so that grid does not line up yet, and the rows here are plain flex markup with the same parts. */

const dayTitle = (iso: string) => (Number.isNaN(Date.parse(iso)) ? 'Unknown date' : new Date(iso).toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' }));

export function CommitGroups({ loc, commits }: { loc: RepoLoc; commits: Commit[] }) {
  const groups = useMemo(() => {
    const out: { title: string; commits: Commit[] }[] = [];
    for (const c of validCommits(commits)) {
      const title = dayTitle(str(c.commit.committer.date));
      const last = out[out.length - 1];
      if (last && last.title === title) last.commits.push(c);
      else out.push({ title, commits: [c] });
    }
    return out;
  }, [commits]);

  return (
    <section aria-label="Commits" className="mb-4">
      <h2 className="sr-only">Commits</h2>
      <Timeline clipSidebar>
        {groups.map((g, i) => (
          <CommitGroup key={g.title} loc={loc} title={g.title} commits={g.commits} clipTop={i === 0} />
        ))}
      </Timeline>
    </section>
  );
}

function CommitGroup({ loc, title, commits, clipTop }: { loc: RepoLoc; title: string; commits: Commit[]; clipTop: boolean }) {
  const groupId = useId();
  return (
    <Timeline.Item style={{ paddingTop: clipTop ? 0 : 'var(--base-size-4)', paddingBottom: 'var(--base-size-4)' }}>
      <Timeline.Badge style={{ backgroundColor: 'var(--bgColor-default)' }}>
        <GitCommitIcon />
      </Timeline.Badge>
      <Timeline.Body className="mt-0">
        <h3 id={groupId} className="text-normal f5 py-1">{`Commits on ${title}`}</h3>
        <div className="color-bg-default position-relative border rounded-2 color-border-default mt-2 d-flex flex-column">
          <ul className="list-style-none" aria-labelledby={groupId}>
            {commits.map((c, i) => (
              <CommitRow key={c.sha} loc={loc} commit={c} last={i === commits.length - 1} />
            ))}
          </ul>
        </div>
      </Timeline.Body>
    </Timeline.Item>
  );
}

function CommitRow({ loc, commit, last }: { loc: RepoLoc; commit: Commit; last: boolean }) {
  const login = commit.author?.login;
  const short = commit.sha.slice(0, 7);
  const message = firstLine(commit.commit.message);
  return (
    <li className={clsx('d-flex flex-items-center px-3 py-2', !last && 'border-bottom')} style={{ gap: 'var(--base-size-8)', minHeight: 56 }}>
      <div className="flex-1" style={{ minWidth: 0 }}>
        <h4 className="f5" style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontWeight: 'var(--base-text-weight-semibold)' }}>
          <PrimerLink as={Link} to={commitPath(loc, commit.sha)} style={{ color: 'var(--fgColor-default)' }} title={message}>
            {message}
          </PrimerLink>
        </h4>
        <div className="d-flex flex-items-center color-fg-muted f6 mt-1" style={{ gap: 'var(--base-size-4)' }}>
          <UserAvatar login={login ?? commit.commit.author.name} src={commit.author?.avatar_url} size={16} />
          <span className="color-fg-default text-bold" title={commit.commit.author.email}>
            {login ?? commit.commit.author.name}
          </span>
          committed
          <RelativeTime datetime={commit.commit.committer.date} tense="past" />
        </div>
      </div>
      <div className="d-none d-sm-flex flex-items-center flex-shrink-0" style={{ gap: 'var(--base-size-8)' }}>
        <div className="d-flex">
          <Tooltip text="View commit details" type="description" direction="s">
            <LinkButton as={Link} to={commitPath(loc, commit.sha)} variant="invisible" size="small" className="text-mono color-fg-muted">
              {short}
            </LinkButton>
          </Tooltip>
          <CopyToClipboardIconButton textToCopy={commit.sha} ariaLabel={`Copy full SHA for ${short}`} size="small" tooltipProps={{ direction: 's' }} />
        </div>
        <Tooltip text="Browse repository at this point" type="description" direction="sw">
          <IconButton as={Link} to={treePath(loc, commit.sha)} icon={FileDirectoryIcon} variant="invisible" size="small" aria-label={`Browse repository at ${short}`} />
        </Tooltip>
      </div>
    </li>
  );
}

/* ---------------------------------------------------------------- files */

/** Stable id for a path (legacy `pathDigest` was a SHA-256 of the path from the server). */
function pathDigest(path: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < path.length; i++) {
    h ^= path.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

const STATUS: Record<string, string> = { added: 'ADDED', removed: 'REMOVED', modified: 'MODIFIED', renamed: 'RENAMED', copied: 'COPIED', changed: 'CHANGED', unchanged: 'MODIFIED' };

interface FileEntry {
  key: string;
  file: FileChange;
  delta: DiffDelta;
  data: DiffEntryData;
}

function toEntry(file: FileChange): FileEntry {
  const status = STATUS[file.status] ?? file.status.toUpperCase();
  const digest = pathDigest(`${file.previous_filename ?? ''}:${file.filename}`);
  const hasPatch = !!file.patch;
  const patch: Patch = {
    status,
    linesChanged: file.changes,
    // A REST file without a patch and without line counts is a binary file (or a pure rename).
    oldTreeEntry: status === 'ADDED' ? null : { mode: 0 },
    newTreeEntry: status === 'REMOVED' ? null : { mode: 0 },
  };
  return {
    key: digest,
    file,
    delta: { path: file.filename, pathDigest: digest, changeType: status },
    data: {
      ...patch,
      path: file.filename,
      pathDigest: digest,
      diffLines: parsePatch(file.patch),
      isBinary: !hasPatch && file.changes === 0 && status !== 'RENAMED' && status !== 'COPIED',
      isTooBig: !hasPatch && file.changes > 0,
    },
  };
}

/**
 * `commentable` turns on review comments in the diffs (needs a ReviewThreadsContext provider);
 * `toolbar` goes to the right of the summary line (the pull request review menu button, as in
 * the legacy PullRequestFilesToolbar).
 */
export function ChangedFiles({ files, commentable = false, toolbar }: { files: FileChange[]; commentable?: boolean; toolbar?: React.ReactNode }) {
  const entries = useMemo(() => files.map(toEntry), [files]);
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(() => new Set());
  const [viewed, setViewed] = useState<ReadonlySet<string>>(() => new Set());
  const [selected, setSelected] = useState<string>('');
  const [filterText, setFilterText] = useState('');
  const [unselectedExt, setUnselectedExt] = useState<ReadonlySet<string>>(() => new Set());

  const adds = files.reduce((n, f) => n + f.additions, 0);
  const dels = files.reduce((n, f) => n + f.deletions, 0);
  const extensionCounts = useMemo(() => getFileExtensionCounts(entries.map((e) => ({ path: e.file.filename }))), [entries]);
  const visible = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    return entries.filter((e) => (!q || e.file.filename.toLowerCase().includes(q)) && !unselectedExt.has(getFileExtension(e.file.filename)));
  }, [entries, filterText, unselectedExt]);
  const deltas = useMemo(() => visible.map((e) => e.delta), [visible]);
  const showTree = entries.length > 1;

  const toggle = (set: ReadonlySet<string>, key: string, on?: boolean) => {
    const next = new Set(set);
    if (on ?? !next.has(key)) next.add(key);
    else next.delete(key);
    return next;
  };
  const scrollTo = useCallback((digest: string) => {
    setSelected(digest);
    setCollapsed((c) => toggle(c, digest, false));
    document.getElementById(`diff-${digest}`)?.scrollIntoView({ block: 'start' });
  }, []);

  return (
    <section aria-label="Files changed">
      <h2 className="sr-only">Files changed</h2>
      <div className="d-flex flex-items-center py-2 mb-2 color-fg-muted gap-2">
        <div className="flex-1">
          Showing&nbsp;<strong className="color-fg-default">{plural(files.length, 'changed file')}</strong>&nbsp;with&nbsp;
          <strong className="color-fg-default">{plural(adds, 'addition')}</strong>&nbsp;and&nbsp;
          <strong className="color-fg-default">{plural(dels, 'deletion')}</strong>.
        </div>
        {toolbar}
      </div>
      <div className="d-flex" style={{ gap: 'var(--base-size-16)' }}>
        {showTree ? (
          <aside className="d-none d-md-block flex-shrink-0" style={{ width: 296, position: 'sticky', top: 'var(--base-size-16)', alignSelf: 'flex-start', maxHeight: 'calc(100vh - 32px)', overflowY: 'auto' }}>
            <div className="mb-2">
              <FileFilterShared
                filterSize="small"
                filterText={filterText}
                onFilterTextChange={setFilterText}
                fileExtensions={extensionCounts}
                unselectedFileExtensions={unselectedExt as Set<string>}
                onFilterChange={(type, { extension }) => setUnselectedExt((s) => toggle(s, extension, type === 'unselectFileExtension'))}
                onClearAllFilters={() => {
                  setFilterText('');
                  setUnselectedExt(new Set());
                }}
                isFilteringActive={!!filterText || unselectedExt.size > 0}
              />
            </div>
            <DiffFileTree diffs={deltas} sortByDiffOrder selectedPathDigest={selected} onSelect={(f) => scrollTo(f.diff.pathDigest)} />
          </aside>
        ) : null}
        <div className="flex-1" style={{ minWidth: 0 }}>
          {visible.length === 0 ? <p className="color-fg-muted">No changed files match the filter.</p> : null}
          {visible.map((e) => {
            const isCollapsed = collapsed.has(e.key);
            const isViewed = viewed.has(e.key);
            const headingId = `diff-heading-${e.key}`;
            return (
              <div key={e.key} id={`diff-${e.key}`} className="mb-3" role="region" aria-labelledby={headingId} style={{ scrollMarginTop: 'var(--base-size-16)' }}>
                <DiffFileHeader
                  headingId={headingId}
                  isCollapsed={isCollapsed}
                  onToggleFileCollapsed={() => setCollapsed((c) => toggle(c, e.key))}
                  onHeaderClick={(ev) => {
                    ev.preventDefault();
                    scrollTo(e.key);
                  }}
                  patchStatus={e.data.status}
                  path={e.file.filename}
                  newPath={e.file.filename}
                  oldPath={e.file.previous_filename ?? e.file.filename}
                  linesAdded={e.file.additions}
                  linesDeleted={e.file.deletions}
                  linesChanged={e.file.changes}
                  isBinary={e.data.isBinary}
                  rightSideContent={
                    <label className={clsx('d-flex flex-items-center f6 border rounded-2 px-2 color-fg-muted', isViewed && 'color-bg-accent')} style={{ gap: 'var(--base-size-4)', height: 28, cursor: 'pointer' }}>
                      <Checkbox
                        checked={isViewed}
                        onChange={(ev) => {
                          const on = ev.currentTarget.checked;
                          setViewed((v) => toggle(v, e.key, on));
                          setCollapsed((c) => toggle(c, e.key, on));
                        }}
                      />
                      Viewed
                    </label>
                  }
                />
                {isCollapsed ? null : (
                  <div className={diffTableStyles.diffBody}>
                    <DiffLines diffEntryData={e.data} tableAriaLabel={`Diff for: ${e.file.filename}`} commentable={commentable} />
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </section>
  );
}
