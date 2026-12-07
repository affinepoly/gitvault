/**
 * All wiki pages (`/{owner}/{repo}/wiki/_pages`), after decoded app/views/wiki/pages.html.erb:
 * `gh-header` with "Pages" and New page, then a Box listing every page (file icon, title,
 * "Last updated …"), Home first (`Wiki::PagesView#pages`).
 */
import { BookIcon, FileIcon } from '@primer/octicons-react';
import { Button } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { useMemo } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { clsx } from 'clsx';
import { sortPages } from '../../api/wiki';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { useDocumentTitle, useWikiBase, WikiBlankslate, type WikiBase } from './WikiPageView';
import { wikiNewPath, wikiPath } from './paths';
import styles from './Wiki.module.css';

export function WikiPagesView() {
  const base = useWikiBase();
  return (
    <TabAsync state={base} what="The wiki" icon={BookIcon} label="Loading pages…">
      {(b) => (b.pages.length === 0 ? <WikiBlankslate writable={b.info.writable} /> : <PagesList base={b} />)}
    </TabAsync>
  );
}

function PagesList({ base }: { base: WikiBase }) {
  const { loc } = useCurrentRepo();
  const pages = useMemo(() => sortPages(base.pages), [base.pages]);
  useDocumentTitle(`Pages · ${loc.owner}/${loc.repo} Wiki`);
  return (
    <div className={styles.Wrapper}>
      <div className={styles.Header}>
        <h1 className={styles.Title}>Pages</h1>
        {base.info.writable ? (
          <div className={styles.Actions}>
            <Button as={RouterLink} to={wikiNewPath(loc)} size="small" variant="primary">
              New page
            </Button>
          </div>
        ) : null}
      </div>
      <div className={clsx(styles.Box, 'mt-4')} id="wiki-content">
        <ul className={styles.List}>
          {pages.map((p) => (
            <li key={p.slug} className={clsx(styles.BoxRow, styles.BoxRowWide)}>
              <div className={styles.PagesRow}>
                <FileIcon className={styles.PagesRowIcon} />
                <div className={styles.PagesRowBody}>
                  <div className={styles.PagesRowTitle}>
                    <RouterLink to={wikiPath(loc, p.slug)}>{p.title}</RouterLink>
                  </div>
                  <div className={styles.PagesRowUpdated}>
                    {p.updated_at ? (
                      <>
                        Last updated <RelativeTime date={new Date(p.updated_at)} />
                      </>
                    ) : null}
                  </div>
                </div>
              </div>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
