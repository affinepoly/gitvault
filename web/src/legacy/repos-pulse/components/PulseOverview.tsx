/**
 * Legacy source: packages/repos-pulse/components/PulseOverview.tsx (and loaders/OverviewLoaders.tsx).
 * Changed: the removed global `Box`/`Box-header`/`Box-title`/`Box-row` classes are
 * PulseOverview.module.css (values from @primer/css-legacy box.scss); `Link--muted` is
 * styles/legacy.module.css; links use hash routes (`#/{owner}/{repo}/pulls?q=…`) and the in-page
 * anchors scroll instead of changing the hash (hash routing); `hpcAttrs` dropped.
 */
import { GitMergeIcon, GitPullRequestIcon, IssueClosedIcon, IssueOpenedIcon } from '@primer/octicons-react';
import { Link, ProgressBar, Spinner } from '@primer/react';
import { clsx } from 'clsx';
import type { MouseEvent } from 'react';
import type { PulseOverviewDataPoint } from '../../../api/insights';
import legacy from '../../../styles/legacy.module.css';
import styles from './PulseOverview.module.css';

function getRatio(type: string, o: PulseOverviewDataPoint): number {
  switch (type) {
    case 'pulls_merged_ratio':
      return o.totalPullRequests === 0 ? 0 : o.mergedPulls.length / o.totalPullRequests;
    case 'pulls_opened_ratio':
      return o.totalPullRequests === 0 ? 0 : o.newPulls.length / o.totalPullRequests;
    case 'issues_opened_ratio':
      return o.totalIssues === 0 ? 0 : o.newIssues.length / o.totalIssues;
    case 'issues_closed_ratio':
      return o.totalIssues === 0 ? 0 : o.closedIssues.length / o.totalIssues;
    default:
      return 0;
  }
}

/** In-page anchor that scrolls (a `#id` href would be read as a route by the hash router). */
const scrollTo = (id: string) => (e: MouseEvent) => {
  e.preventDefault();
  document.getElementById(id)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
};

export function PulseOverview({ overviewData, repoHref }: { overviewData: PulseOverviewDataPoint; repoHref: string }) {
  const pullsMergedRatio = getRatio('pulls_merged_ratio', overviewData);
  const pullsOpenedRatio = getRatio('pulls_opened_ratio', overviewData);
  const issuesClosedRatio = getRatio('issues_closed_ratio', overviewData);
  const issuesOpenedRatio = getRatio('issues_opened_ratio', overviewData);
  const overlay = (left: number, width: number) => ({ left: `${left * 100}%`, top: 0, width: `${width * 100}%`, height: '100%', zIndex: 1 });
  const statLink = clsx('d-block color-fg-default no-underline', legacy.linkMuted);

  return (
    <div className={styles.box}>
      <div className={styles.boxHeader}>
        <h3 className={styles.boxTitle}>Overview</h3>
      </div>

      <ul>
        <li className={clsx(styles.boxRow, 'p-0 d-flex flex-wrap')}>
          <div className="col-12 col-md-6 px-3 py-4">
            <div className="position-relative">
              <ProgressBar aria-label="Pull requests">
                <ProgressBar.Item progress={pullsMergedRatio * 100} aria-label="Merged pull requests" style={{ backgroundColor: 'var(--bgColor-done-emphasis)' }} />
                <ProgressBar.Item progress={pullsOpenedRatio * 100} aria-label="Open pull requests" style={{ backgroundColor: 'var(--bgColor-success-emphasis)' }} />
              </ProgressBar>
              {pullsMergedRatio > 0 && <Link href={`${repoHref}/pulls?q=is%3Apr+is%3Aclosed`} className="position-absolute" style={overlay(0, pullsMergedRatio)} aria-label="View merged pull requests" />}
              {pullsOpenedRatio > 0 && <Link href={`${repoHref}/pulls?q=is%3Apr+is%3Aopen`} className="position-absolute" style={overlay(pullsMergedRatio, pullsOpenedRatio)} aria-label="View open pull requests" />}
            </div>
            <div className="mt-2">
              <span className="text-emphasized">{overviewData.newPulls.length + overviewData.mergedPulls.length}</span> Active pull requests
            </div>
          </div>

          <div className="col-12 col-md-6 px-3 py-4">
            <div className="position-relative">
              <ProgressBar aria-label="Issues">
                <ProgressBar.Item progress={issuesClosedRatio * 100} aria-label="Closed issues" style={{ backgroundColor: 'var(--bgColor-danger-emphasis)' }} />
                <ProgressBar.Item progress={issuesOpenedRatio * 100} aria-label="Active issues" style={{ backgroundColor: 'var(--bgColor-success-emphasis)' }} />
              </ProgressBar>
              {issuesClosedRatio > 0 && <Link href={`${repoHref}/issues?q=is%3Aissue+is%3Aclosed`} className="position-absolute" style={overlay(0, issuesClosedRatio)} aria-label="View closed issues" />}
              {issuesOpenedRatio > 0 && <Link href={`${repoHref}/issues?q=is%3Aissue+is%3Aopen`} className="position-absolute" style={overlay(issuesClosedRatio, issuesOpenedRatio)} aria-label="View open issues" />}
            </div>
            <div className="mt-2">
              <span className="text-emphasized">{overviewData.newIssues.length + overviewData.closedIssues.length}</span> Active issues
            </div>
          </div>
        </li>

        <li className={clsx(styles.boxRow, 'p-0')}>
          <ul className="list-style-none text-center d-flex flex-wrap">
            <li className="p-3 col-12 col-sm-6 col-md-3 border-bottom border-sm-right border-md-bottom-0 color-border-muted">
              <Link href="#merged-pull-requests" onClick={scrollTo('merged-pull-requests')} className={statLink}>
                <span className="d-block h4 color-fg-default">
                  <GitMergeIcon className="color-fg-done" /> {overviewData.mergedPulls.length}
                </span>
                <span className="color-fg-muted">Merged pull requests</span>
              </Link>
            </li>
            <li className="p-3 col-12 col-sm-6 col-md-3 border-bottom border-md-bottom-0 border-md-right color-border-muted">
              <Link href="#opened-pull-requests" onClick={scrollTo('opened-pull-requests')} className={statLink}>
                <span className="d-block h4 color-fg-default">
                  <GitPullRequestIcon className="color-fg-success" /> {overviewData.newPulls.length}
                </span>
                <span className="color-fg-muted">Open pull requests</span>
              </Link>
            </li>
            <li className="p-3 col-12 col-sm-6 col-md-3 border-bottom border-sm-bottom-0 border-sm-right color-border-muted">
              <Link href="#closed-issues" onClick={scrollTo('closed-issues')} className={statLink}>
                <span className="d-block h4 color-fg-default">
                  <IssueClosedIcon className="color-fg-done" /> {overviewData.closedIssues.length}
                </span>
                <span className="color-fg-muted">Closed issues</span>
              </Link>
            </li>
            <li className="p-3 col-12 col-sm-6 col-md-3">
              <Link href="#opened-issues" onClick={scrollTo('opened-issues')} className={statLink}>
                <span className="d-block h4 color-fg-default">
                  <IssueOpenedIcon className="color-fg-success" /> {overviewData.newIssues.length}
                </span>
                <span className="color-fg-muted">New issues</span>
              </Link>
            </li>
          </ul>
        </li>
      </ul>
    </div>
  );
}

/** Legacy loaders/OverviewLoaders.tsx */
export const SkeletonLoaderOverview = () => (
  <div className={clsx(styles.box, 'position-relative')}>
    <div className={styles.boxHeader}>
      <h3 className={styles.boxTitle}>Overview</h3>
    </div>
    <div className={clsx(styles.boxRow, 'p-0')}>
      <div className="d-flex flex-wrap flex-items-center flex-justify-center" style={{ height: 162 }}>
        <Spinner />
      </div>
    </div>
  </div>
);
