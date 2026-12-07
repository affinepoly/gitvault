/*
 * Releases page. The legacy releases page was server-rendered (its stylesheet bundle is a stub in
 * the dump); this follows its look: a Releases / Tags sub-navigation, then one entry per release
 * with a left column (date, tag, commit) and a bordered card (title, Latest / Pre-release / Draft
 * labels, rendered Markdown notes). The Latest rule matches legacy SidebarReleases.
 * Stubs: "Draft a new release" (no write API), assets (no asset storage).
 */
import { GitCommitIcon, TagIcon } from '@primer/octicons-react';
import { Button, Label } from '@primer/react';
import { RelativeTime } from '../components/RelativeTime';
import { Blankslate } from '@primer/react/experimental';
import { Link } from 'react-router-dom';

import type { Release } from '../api';
import { useApi } from '../app/ApiContext';
import { commitPath, refsPath, releaseTagPath, releasesPath, treePath, type RepoLoc } from '../app/paths';
import { Async, useAsync } from '../components/common';
import { RenderedFile } from '../code-view/Readme';
import { useCurrentRepo } from '../repos/RepoContext';
import styles from './ReleasesView.module.css';
import legacy from '../styles/legacy.module.css';

/** Releases / Tags sub-navigation with the Draft button (legacy releases header). */
export function ReleasesHead({ loc }: { loc: RepoLoc }) {
  return (
    <div className={styles.Head}>
      <nav className={styles.SubNav} aria-label="Releases and Tags">
        <Link to={releasesPath(loc)} aria-current="page" className={styles.SubNavItem}>
          Releases
        </Link>
        <Link to={refsPath(loc)} className={styles.SubNavItem}>
          Tags
        </Link>
      </nav>
      <Button inactive title="Not available yet">
        Draft a new release
      </Button>
    </div>
  );
}

export function ReleasesView() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const state = useAsync(() => api.releases(loc), [api, loc]);
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <ReleasesHead loc={loc} />
      <h1 className="sr-only">Releases: {loc.owner}/{loc.repo}</h1>
      <Async state={state} label="Loading releases…">
        {(rels) =>
          rels.length ? (
            <ReleaseList loc={loc} rels={rels} />
          ) : (
            <Blankslate border spacious>
              <Blankslate.Visual>
                <TagIcon size="medium" />
              </Blankslate.Visual>
              <Blankslate.Heading>There aren’t any releases here</Blankslate.Heading>
              <Blankslate.Description>Releases are published from tags and contain release notes and links to binary files.</Blankslate.Description>
            </Blankslate>
          )
        }
      </Async>
    </div>
  );
}

function ReleaseList({ loc, rels }: { loc: RepoLoc; rels: Release[] }) {
  const latest = rels.find((r) => !r.draft && !r.prerelease);
  return (
    <div>
      {rels.map((r) => (
        <ReleaseEntry key={r.id} loc={loc} release={r} latest={r === latest} />
      ))}
    </div>
  );
}

export function ReleaseEntry({ loc, release: r, latest }: { loc: RepoLoc; release: Release; latest: boolean }) {
  const date = r.published_at ?? r.created_at;
  const isSha = /^[0-9a-f]{40}$/i.test(r.target_commitish);
  return (
    <section className={styles.Entry} aria-labelledby={`release-${r.id}`}>
      <div className={styles.Side}>
        <span className="fgColor-muted">
          <RelativeTime datetime={date} format="auto" />
        </span>
        <Link to={treePath(loc, r.tag_name)} className={styles.SideLink}>
          <TagIcon />
          <span className="css-truncate css-truncate-target">{r.tag_name}</span>
        </Link>
        <Link to={isSha ? commitPath(loc, r.target_commitish) : treePath(loc, r.target_commitish)} className={styles.SideLink}>
          <GitCommitIcon />
          <code>{isSha ? r.target_commitish.slice(0, 7) : r.target_commitish}</code>
        </Link>
      </div>
      <div className={styles.Card}>
        <div className={styles.CardHeader}>
          <h2 id={`release-${r.id}`} className={styles.Title}>
            <Link to={releaseTagPath(loc, r.tag_name)} className={legacy.linkPrimary}>
              {r.name || r.tag_name}
            </Link>
          </h2>
          {latest ? <Label variant="success">Latest</Label> : null}
          {r.prerelease ? <Label variant="attention">Pre-release</Label> : null}
          {r.draft ? <Label variant="secondary">Draft</Label> : null}
        </div>
        <div className={styles.Body}>
          {r.body ? (
            <RenderedFile loc={loc} refName={r.tag_name} dir="" name="RELEASE.md" text={r.body} />
          ) : (
            <p className="fgColor-muted mb-0">No release notes.</p>
          )}
        </div>
      </div>
    </section>
  );
}
