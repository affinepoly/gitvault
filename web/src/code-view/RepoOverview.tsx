/*
 * Repository overview after the legacy packages/repos-overview (ReposOverview.tsx,
 * components/OverviewContent.tsx, OverviewRepoFiles.tsx) and the repository title row and
 * About sidebar the legacy server rendered around it. Kept: title row (owner avatar, name,
 * visibility label, Watch/Fork/Star with counts), the control row (ref selector, Branches and
 * Tags counts, "Go to file", Code button), the file table with the latest commit bar, the README
 * box and the About/Releases sidebar. "Add file" offers "Create new file" (the web editor).
 * Stubs (no backend yet): Watch/Fork/Star actions, upload,
 * the Code button's clone panel only shows the clone URL, Languages.
 */
import { httpUrl } from '../components/safe-url';
import { CopyToClipboardIconButton } from '../legacy/diff-file-header/CopyToClipboardIconButton';
import { BookIcon, CodeIcon, EyeIcon, GitBranchIcon, KebabHorizontalIcon, LawIcon, PulseIcon, RepoForkedIcon, SearchIcon, StarIcon, TagIcon, TriangleDownIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, AnchoredOverlay, Button, CounterLabel, IconButton, Label, Link as PrimerLink, TextInput } from '@primer/react';
import { RelativeTime } from '../components/RelativeTime';
import { clsx } from 'clsx';
import { useState } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import type { Release, Repo } from '../api';
import { useApi } from '../app/ApiContext';
import { AddFileButton } from './edit/AddFileButton';
import { branchesPath, ownerPath, refsPath, releasesPath, repoPath, treePath, type RepoLoc } from '../app/paths';
import { useAsync } from '../components/common';
import { RefSelector } from '../legacy/ref-selector/RefSelector';
import { UserAvatar } from '../shell/UserAvatar';
import type { CodePayload } from './data';
import { DirectoryContent } from './DirectoryContent';
import { ReadmeSection } from './ReadmeSection';
import styles from './RepoOverview.module.css';
import legacy from '../styles/legacy.module.css';

export function RepoTitleRow({ loc, repo }: { loc: RepoLoc; repo: Repo }) {
  const visibility = repo.visibility ?? (repo.private ? 'private' : 'public');
  const stub = 'Not available yet';
  return (
    <div className={styles.TitleRow}>
      <div className={styles.Title}>
        <UserAvatar login={loc.owner} src={repo.owner.avatar_url} size={24} square={repo.owner.type === 'Organization'} />
        <h1 className={styles.Name}>
          <Link to={repoPath(loc)} className={legacy.linkPrimary}>
            {loc.repo}
          </Link>
        </h1>
        <Label variant="secondary" className={styles.Visibility}>
          {visibility.charAt(0).toUpperCase() + visibility.slice(1)}
        </Label>
        {repo.archived ? <Label variant="attention">Public archive</Label> : null}
      </div>
      <ul className={styles.Actions} aria-label="Repository actions">
        <li>
          <Button size="small" leadingVisual={EyeIcon} trailingAction={TriangleDownIcon} count={repo.subscribers_count ?? 0} title={stub}>
            Watch
          </Button>
        </li>
        <li>
          <Button size="small" leadingVisual={RepoForkedIcon} count={repo.forks_count ?? 0} title={stub}>
            Fork
          </Button>
        </li>
        <li>
          <Button size="small" leadingVisual={StarIcon} count={repo.stargazers_count ?? 0} title={stub}>
            Star
          </Button>
        </li>
      </ul>
    </div>
  );
}

export function RepoOverview({ loc, repo, data }: { loc: RepoLoc; repo: Repo; data: CodePayload }) {
  const navigate = useNavigate();
  const { refs, ref } = data;
  const goToFile = () => void navigate(`${treePath(loc, ref)}?search=1`);
  return (
    <div className={clsx('container-xl', styles.Page)}>
      <RepoTitleRow loc={loc} repo={repo} />
      <div className={styles.Layout}>
        <div className={styles.Main}>
          <div className={styles.Controls}>
            <div className={styles.ControlsLeft}>
              <RefSelector
                currentCommitish={ref}
                defaultBranch={repo.default_branch}
                refs={refs}
                selectedRefType={data.refType}
                getHref={(r) => (r === repo.default_branch ? repoPath(loc) : treePath(loc, r))}
                buttonClassName="overview-ref-selector"
                canCreate={!!repo.permissions?.push}
                idEnding="overview"
              />
              <div className={styles.Counts}>
                <Button as={Link} to={branchesPath(loc)} leadingVisual={GitBranchIcon} variant="invisible" className={styles.CountButton}>
                  <span>
                    <strong className="fgColor-default">{refs.branches.length} </strong>
                    <span className="fgColor-muted">{refs.branches.length === 1 ? 'Branch' : 'Branches'}</span>
                  </span>
                </Button>
                <Button as={Link} to={refsPath(loc)} leadingVisual={TagIcon} variant="invisible" className={styles.CountButton}>
                  <span>
                    <strong className="fgColor-default">{refs.tags.length} </strong>
                    <span className="fgColor-muted">{refs.tags.length === 1 ? 'Tag' : 'Tags'}</span>
                  </span>
                </Button>
              </div>
            </div>
            <div className={styles.ControlsRight}>
              <div className={styles.GoToFile}>
                <TextInput
                  leadingVisual={SearchIcon}
                  trailingVisual={() => <kbd className={styles.Kbd}>t</kbd>}
                  placeholder="Go to file"
                  aria-label="Go to file"
                  onFocus={goToFile}
                  readOnly
                />
              </div>
              <Button className={styles.GoToFileButton} onClick={goToFile}>
                Go to file
              </Button>
              <AddFileButton loc={loc} refName={ref} path="" canEdit={data.refType === 'branch' && !!repo.permissions?.push} />
              <CodeButton loc={loc} />
              <div className={styles.More}>
                <ActionMenu>
                  <ActionMenu.Anchor>
                    <IconButton icon={KebabHorizontalIcon} aria-label="Open more actions menu" />
                  </ActionMenu.Anchor>
                  <ActionMenu.Overlay>
                    <ActionList>
                      <ActionList.LinkItem as={Link} to={branchesPath(loc)}>
                        <ActionList.LeadingVisual>
                          <GitBranchIcon />
                        </ActionList.LeadingVisual>
                        Branches
                      </ActionList.LinkItem>
                      <ActionList.LinkItem as={Link} to={refsPath(loc)}>
                        <ActionList.LeadingVisual>
                          <TagIcon />
                        </ActionList.LeadingVisual>
                        Tags
                      </ActionList.LinkItem>
                      <ActionList.Divider />
                      <ActionList.Item onSelect={goToFile}>
                        <ActionList.LeadingVisual>
                          <SearchIcon />
                        </ActionList.LeadingVisual>
                        Go to file
                      </ActionList.Item>
                    </ActionList>
                  </ActionMenu.Overlay>
                </ActionMenu>
              </div>
            </div>
          </div>
          <DirectoryContent key={`${ref}:`} loc={loc} refName={ref} path="" entries={data.tree.tree} overview />
          <ReadmeSection loc={loc} refName={ref} dir="" tree={data.tree} />
        </div>
        <aside className={styles.Sidebar} aria-label="About this repository">
          <AboutSection loc={loc} repo={repo} hasReadme={data.tree.tree.some((e) => /^readme/i.test(e.path))} />
          <ReleasesSection loc={loc} />
        </aside>
      </div>
    </div>
  );
}

/** The green Code button; the legacy dropdown (local clone / Codespaces tabs) is reduced to the clone URL. */
function CodeButton({ loc }: { loc: RepoLoc }) {
  const [open, setOpen] = useState(false);
  const url = `${location.origin}/${loc.owner}/${loc.repo}.git`;
  return (
    <AnchoredOverlay
      open={open}
      onOpen={() => setOpen(true)}
      onClose={() => setOpen(false)}
      align="end"
      width="large"
      renderAnchor={(p) => (
        <Button {...p} variant="primary" leadingVisual={CodeIcon} trailingAction={TriangleDownIcon}>
          Code
        </Button>
      )}
    >
      <div className="p-3">
        <h3 className="f5 text-bold mb-2">Clone</h3>
        <p className="f6 fgColor-muted mb-2">HTTPS clone URL (cloning over HTTP is not served by this backend yet).</p>
        <div className="d-flex gap-2">
          <TextInput aria-label="Clone URL" readOnly value={url} block monospace onFocus={(e) => e.currentTarget.select()} />
          <CopyToClipboardIconButton textToCopy={url} ariaLabel="Copy URL to clipboard" />
        </div>
      </div>
    </AnchoredOverlay>
  );
}

function AboutSection({ loc, repo, hasReadme }: { loc: RepoLoc; repo: Repo; hasReadme: boolean }) {
  return (
    <div className={styles.SidebarSection}>
      <h2 className={styles.SidebarHeading}>About</h2>
      {repo.description ? <p className={styles.Description}>{repo.description}</p> : <p className="fgColor-muted f5 mb-3"><em>No description, website, or topics provided.</em></p>}
      {repo.homepage ? (
        <p className="mb-3">
          {httpUrl(repo.homepage) ? (
            <PrimerLink href={httpUrl(repo.homepage) ?? undefined} rel="nofollow noopener noreferrer" className="text-bold">
              {repo.homepage.replace(/^https?:\/\//, '')}
            </PrimerLink>
          ) : (
            // Not an http(s) URL (e.g. `javascript:`): plain text, never a link.
            <span className="text-bold">{repo.homepage}</span>
          )}
        </p>
      ) : null}
      {repo.topics?.length ? (
        <div className="d-flex flex-wrap gap-1 mb-3">
          {repo.topics.map((t) => (
            <Label key={t} variant="accent" size="large">
              {t}
            </Label>
          ))}
        </div>
      ) : null}
      <h3 className="sr-only">Resources</h3>
      <ul className={styles.Facts}>
        {hasReadme ? (
          <li>
            <a href="#readme" className={legacy.linkMuted}>
              <BookIcon className="mr-2" />
              Readme
            </a>
          </li>
        ) : null}
        {repo.license ? (
          <li>
            <span className={legacy.linkMuted}>
              <LawIcon className="mr-2" />
              {repo.license.name}
            </span>
          </li>
        ) : null}
        <li>
          <Link to={`${repoPath(loc)}/activity`} className={legacy.linkMuted}>
            <PulseIcon className="mr-2" />
            Activity
          </Link>
        </li>
        <li>
          <span className={legacy.linkMuted}>
            <StarIcon className="mr-2" />
            <strong>{repo.stargazers_count ?? 0}</strong> stars
          </span>
        </li>
        <li>
          <span className={legacy.linkMuted}>
            <EyeIcon className="mr-2" />
            <strong>{repo.subscribers_count ?? 0}</strong> watching
          </span>
        </li>
        <li>
          <span className={legacy.linkMuted}>
            <RepoForkedIcon className="mr-2" />
            <strong>{repo.forks_count ?? 0}</strong> forks
          </span>
        </li>
      </ul>
      <p className="f6 mt-2">
        <Link to={ownerPath(loc.owner)} className={legacy.linkMuted}>
          More from {loc.owner}
        </Link>
      </p>
    </div>
  );
}

/** Sidebar releases entry (legacy packages/code-view-sidebar/components/SidebarReleases.tsx). */
function ReleasesSection({ loc }: { loc: RepoLoc }) {
  const { api } = useApi();
  const state = useAsync(() => api.releases(loc), [api, loc]);
  const rels: Release[] = state.status === 'ok' ? state.data.filter((r) => !r.draft) : [];
  const latest = rels.find((r) => !r.prerelease);
  return (
    <div className={styles.SidebarSection}>
      <h2 className={styles.SidebarHeading}>
        <Link to={releasesPath(loc)} className={legacy.linkPrimary}>
          Releases
        </Link>
        {rels.length ? <CounterLabel className="ml-1">{rels.length}</CounterLabel> : null}
      </h2>
      {latest ? (
        <Link to={releasesPath(loc)} className={clsx(styles.ReleaseEntry, legacy.linkPrimary)}>
          <TagIcon className="fgColor-success mt-1" />
          <span className="d-flex flex-column ml-2 min-width-0">
            <span className="d-flex flex-items-center gap-2">
              <span className="text-bold css-truncate css-truncate-target">{latest.name || latest.tag_name}</span>
              <Label variant="success">Latest</Label>
            </span>
            <span className="fgColor-muted f6">
              <RelativeTime datetime={latest.published_at ?? latest.created_at} tense="past" />
            </span>
          </span>
        </Link>
      ) : (
        <div className="fgColor-muted f6">No releases published</div>
      )}
      {rels.length > 1 ? (
        <Link to={releasesPath(loc)} className="f6 d-block mt-2">
          + {rels.length - 1} release{rels.length - 1 === 1 ? '' : 's'}
        </Link>
      ) : null}
    </div>
  );
}
