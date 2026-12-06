/**
 * The "Pages" box of the wiki sidebar, after decoded app/views/wiki/_pages_partial.html.erb,
 * _pages_partial_entry.html.erb and _toc.html.erb, with the behaviour of
 * /work/frontend/app/assets/modules/wiki.ts (collapse toggle, per-page table of contents toggle,
 * filter, "Show N more pages") and the bundles/wiki/wiki.scss chevron rotation.
 *
 * Changed: the table of contents of other pages was an include-fragment of `wiki/:id/_toc`;
 * here it is built from the page's Markdown, fetched when the entry is expanded. The filter
 * matches page titles only (the legacy filterable list also matched the loaded TOC text).
 */
import { TriangleDownIcon } from '@primer/octicons-react';
import { CounterLabel, Spinner, TextInput } from '@primer/react';
import { useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import { useApi } from '../../app/ApiContext';
import { getWikiPage, tocFromMarkdown, type TocEntry, type WikiPageSummary } from '../../api/wiki';
import type { RepoLoc } from '../../app/paths';
import { clsx } from 'clsx';
import { wikiPath } from './paths';
import styles from './Wiki.module.css';

/** `Wiki::PagesSidebarView::LIMIT` */
export const SIDEBAR_LIMIT = 15;

export function scrollToHeading(anchor: string): void {
  document.getElementById(`wiki-${anchor}`)?.scrollIntoView({ block: 'start' });
}

export function WikiPagesBox({
  loc,
  pages,
  current,
  currentToc,
  collapsed: initiallyCollapsed,
}: {
  loc: RepoLoc;
  pages: WikiPageSummary[];
  current?: string;
  currentToc: TocEntry[];
  collapsed: boolean;
}) {
  const [collapsed, setCollapsed] = useState(initiallyCollapsed);
  const [filter, setFilter] = useState('');
  const [showMore, setShowMore] = useState(false);
  const q = filter.trim().toLowerCase();
  const shown = useMemo(() => (q ? pages.filter((p) => p.title.toLowerCase().includes(q)) : pages), [pages, q]);
  const limited = q || showMore ? shown : shown.slice(0, SIDEBAR_LIMIT);
  const more = q || showMore ? 0 : Math.max(0, shown.length - SIDEBAR_LIMIT);

  return (
    <div className={clsx(styles.Box, styles.Shadow)}>
      <div className={clsx(styles.BoxHeader, styles.PagesHeader, collapsed && styles.HeaderCollapsed)} onClick={() => setCollapsed((c) => !c)}>
        <h2 className={styles.BoxTitle} id="wiki-pages-box-heading">
          <button
            type="button"
            aria-label="Wiki pages"
            aria-controls="wiki-pages-toc"
            aria-expanded={!collapsed}
            className={clsx(styles.ChevronButton, styles.PagesToggle)}
            onClick={(e) => {
              e.stopPropagation();
              setCollapsed((c) => !c);
            }}
          >
            <TriangleDownIcon className={clsx(styles.Chevron, !collapsed && styles.ChevronOpen)} />
          </button>
          <span>
            Pages <CounterLabel scheme="primary">{pages.length}</CounterLabel>
          </span>
        </h2>
      </div>
      <div id="wiki-pages-toc" hidden={collapsed}>
        <div className={styles.FilterBar}>
          <TextInput
            size="small"
            block
            placeholder="Find a page or section…"
            aria-label="Find a page or section"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
        </div>
        <ul className={styles.List}>
          {limited.map((p) => (
            <li key={p.slug} className={styles.BoxRow}>
              <PageEntry loc={loc} page={p} isCurrent={p.slug === current} currentToc={currentToc} />
            </li>
          ))}
          {limited.length === 0 ? <li className={clsx(styles.BoxRow, 'fgColor-muted f6')}>No pages match.</li> : null}
        </ul>
        {more > 0 ? (
          <div className={styles.MoreLink}>
            <button type="button" className={styles.MoreButton} onClick={() => setShowMore(true)}>
              Show {more} more {more === 1 ? 'page' : 'pages'}…
            </button>
          </div>
        ) : null}
      </div>
    </div>
  );
}

function PageEntry({ loc, page, isCurrent, currentToc }: { loc: RepoLoc; page: WikiPageSummary; isCurrent: boolean; currentToc: TocEntry[] }) {
  const { api } = useApi();
  const [open, setOpen] = useState(isCurrent);
  const [toc, setToc] = useState<TocEntry[] | null>(isCurrent ? currentToc : null);
  const [loading, setLoading] = useState(false);
  const entries = isCurrent ? currentToc : toc;
  const tocId = `${page.slug}-table-of-contents`;

  const toggle = () => {
    const next = !open;
    setOpen(next);
    if (next && entries === null && !loading) {
      setLoading(true);
      getWikiPage(api, loc.owner, loc.repo, page.slug).then(
        (p) => setToc(p.format === 'markdown' ? tocFromMarkdown(p.content) : []),
        () => setToc([]),
      ).finally(() => setLoading(false));
    }
  };

  return (
    <div>
      <div className={styles.PageEntry}>
        <button
          type="button"
          aria-label={`Structure for ${page.title}`}
          aria-expanded={open}
          aria-controls={tocId}
          className={clsx(styles.ChevronButton, styles.TocButton, isCurrent && currentToc.length === 0 && styles.Hidden)}
          onClick={toggle}
        >
          {loading ? <Spinner size="small" srText={null} /> : <TriangleDownIcon className={clsx(styles.Chevron, open && styles.ChevronOpen)} />}
        </button>
        <Link to={wikiPath(loc, page.slug)} className={styles.PageLink} aria-current={isCurrent ? 'page' : undefined}>
          <span className={styles.PageLinkText}>{page.title}</span>
        </Link>
      </div>
      <div id={tocId} hidden={!open}>
        {entries && entries.length > 0 ? (
          <ul className={styles.Toc}>
            {entries.map((e) => (
              <li key={e.anchor} className={styles.TocItem} style={{ paddingLeft: e.level * 12 }}>
                {isCurrent ? (
                  <a
                    href={`#${wikiPath(loc, page.slug)}?h=${encodeURIComponent(e.anchor)}`}
                    onClick={(ev) => {
                      ev.preventDefault();
                      scrollToHeading(e.anchor);
                    }}
                  >
                    {e.text}
                  </a>
                ) : (
                  <Link to={`${wikiPath(loc, page.slug)}?h=${encodeURIComponent(e.anchor)}`}>{e.text}</Link>
                )}
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </div>
  );
}
