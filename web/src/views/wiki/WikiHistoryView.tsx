/**
 * Page history (`/{owner}/{repo}/wiki/{page}/_history?page=`), after decoded
 * app/views/wiki/history.html.erb: "History / {title}" header with Edit page / New page, a
 * condensed "Revisions" Box (message, avatar, author, "committed …", short SHA linking to the
 * page at that revision) and the Newer / Older paginator (`simple_paginate`).
 *
 * Changed: the revision checkboxes and "Compare revisions" are left out until a compare
 * endpoint exists for the wiki repository (see the report / docs gap list).
 */
import { BookIcon } from '@primer/octicons-react';
import { Button } from '@primer/react';
import { RelativeTime } from '../../components/RelativeTime';
import { Link as RouterLink, useParams, useSearchParams } from 'react-router-dom';
import { clsx } from 'clsx';
import { useApi } from '../../app/ApiContext';
import { ownerPath } from '../../app/paths';
import { useAsync } from '../../components/common';
import { getWikiPage, listWikiRevisions } from '../../api/wiki';
import { useCurrentRepo } from '../../repos/RepoContext';
import { UserAvatar } from '../../shell/UserAvatar';
import { TabAsync } from '../repo-tabs/Unavailable';
import { useDocumentTitle, useWikiBase } from './WikiPageView';
import { wikiNewPath, wikiPath } from './paths';
import styles from './Wiki.module.css';

export function WikiHistoryView() {
  const { page: slug = 'Home' } = useParams();
  const [params, setParams] = useSearchParams();
  const pageNo = Math.max(1, Number(params.get('page') ?? 1) || 1);
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const base = useWikiBase();
  const data = useAsync(async () => {
    const [page, revs] = await Promise.all([getWikiPage(api, loc.owner, loc.repo, slug), listWikiRevisions(api, loc.owner, loc.repo, slug, pageNo)]);
    return { page, revs };
  }, [api, loc.owner, loc.repo, slug, pageNo]);
  const title = data.status === 'ok' ? data.data.page.title : slug.replace(/-/g, ' ');
  useDocumentTitle(`History for ${title} · ${loc.owner}/${loc.repo} Wiki`);
  const writable = base.status === 'ok' && base.data.info.writable;

  return (
    <TabAsync state={data} what="The wiki" icon={BookIcon} label="Loading history…">
      {({ page, revs }) => (
        <div className={styles.Wrapper} id="wiki-wrapper">
          <div className={styles.Header}>
            <h1 className={styles.Title}>
              <RouterLink to={wikiPath(loc, page.slug)}>History</RouterLink> <span className={styles.Divider}>/</span> {page.title}
            </h1>
            {writable ? (
              <div className={styles.Actions}>
                <Button as={RouterLink} to={wikiPath(loc, page.slug, '_edit')} size="small">
                  Edit page
                </Button>
                <Button as={RouterLink} to={wikiNewPath(loc)} size="small" variant="primary">
                  New page
                </Button>
              </div>
            ) : null}
          </div>
          <div className="mt-4">
            <div className={styles.Box}>
              <div className={clsx(styles.BoxHeader, styles.BoxHeaderPadded)}>
                <h2 className={styles.BoxTitle}>Revisions</h2>
              </div>
              <ul className={styles.List}>
                {revs.items.map((v) => (
                  <li key={v.sha} className={clsx(styles.BoxRow, styles.BoxRowCondensed, 'd-flex')}>
                    <div className="d-flex flex-column flex-auto" style={{ minWidth: 0 }}>
                      <p className={styles.RevMessage}>{v.message.trim() || 'No commit message'}</p>
                      <div className={styles.RevMeta}>
                        {v.author.login ? (
                          <RouterLink to={ownerPath(v.author.login)}>
                            <UserAvatar login={v.author.login} src={v.author.avatar_url ?? undefined} size={16} square />
                            <span className="text-bold">{v.author.login}</span>
                          </RouterLink>
                        ) : (
                          <span>
                            <UserAvatar login={v.author.name} size={16} square /> <span className="text-bold">{v.author.name}</span>
                          </span>
                        )}
                        committed <RelativeTime date={new Date(v.committed_at)} />
                      </div>
                    </div>
                    <div className={styles.RevSha}>
                      <RouterLink to={wikiPath(loc, page.slug, v.sha)}>{v.sha.slice(0, 7)}</RouterLink>
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          </div>
          {revs.links.prev || revs.links.next ? (
            <nav className={styles.Paginate} aria-label="Pagination">
              <div className="d-flex gap-2">
                <Button size="small" disabled={!revs.links.prev} onClick={() => setParams({ page: String(pageNo - 1) })}>
                  Newer
                </Button>
                <Button size="small" disabled={!revs.links.next} onClick={() => setParams({ page: String(pageNo + 1) })}>
                  Older
                </Button>
              </div>
            </nav>
          ) : null}
        </div>
      )}
    </TabAsync>
  );
}
