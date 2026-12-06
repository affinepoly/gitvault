/**
 * Wiki page (`#/{owner}/{repo}/wiki[/{page}[/{revision}]]`), after decoded app/views/wiki/show.html.erb:
 * `gh-header` with the title, Edit / New page buttons and "Jump to bottom" on narrow screens,
 * the "{author} edited this page {time} · N revisions" meta line, the page body with the custom
 * footer, and the right sidebar (Pages box, custom sidebar, "Clone this wiki locally").
 * `/wiki` without a page shows Home, or the blank_slate.html.erb welcome when the wiki is empty.
 *
 * Changed: Markdown rendered in the browser (WikiMarkdown); a missing page offers to create it
 * (writable) instead of Gollum's redirect; the clone box copies with the Clipboard API.
 */
import { BookIcon, CopyIcon, CheckIcon, FileIcon, PencilIcon, PlusIcon } from '@primer/octicons-react';
import { Button, IconButton, RelativeTime, TextInput } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Link as RouterLink, useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { clsx } from 'clsx';
import { useApi } from '../../app/ApiContext';
import { ownerPath } from '../../app/paths';
import { ErrorBox, useAsync } from '../../components/common';
import { getWikiInfo, getWikiPage, listWikiPages, sortPages, tocFromMarkdown, type WikiInfo, type WikiPage, type WikiPageSummary, type WikiSpecialPage } from '../../api/wiki';
import { useCurrentRepo } from '../../repos/RepoContext';
import { isNotServed, TabAsync } from '../repo-tabs/Unavailable';
import { WikiMarkdown } from './WikiMarkdown';
import { scrollToHeading, WikiPagesBox } from './WikiPagesBox';
import { wikiNewPath, wikiPath } from './paths';
import styles from './Wiki.module.css';

export interface WikiBase {
  info: WikiInfo;
  pages: WikiPageSummary[];
}

/** Wiki info and the page list, shared by the wiki pages. */
export function useWikiBase() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  return useAsync<WikiBase>(async () => {
    const [info, pages] = await Promise.all([getWikiInfo(api, loc.owner, loc.repo), listWikiPages(api, loc.owner, loc.repo)]);
    return { info, pages };
  }, [api, loc.owner, loc.repo]);
}

export function useDocumentTitle(title: string) {
  useEffect(() => {
    const prev = document.title;
    document.title = title;
    return () => {
      document.title = prev;
    };
  }, [title]);
}

export function WikiPageView() {
  const { page: slug, version } = useParams();
  const base = useWikiBase();
  return (
    <TabAsync state={base} what="The wiki" icon={BookIcon} label="Loading wiki…">
      {(b) => (b.pages.length === 0 && !slug ? <WikiBlankslate writable={b.info.writable} /> : <PageLoader base={b} slug={slug ?? 'Home'} version={version} />)}
    </TabAsync>
  );
}

/** decoded app/views/wiki/blank_slate.html.erb */
export function WikiBlankslate({ writable }: { writable: boolean }) {
  const { loc, repo } = useCurrentRepo();
  useDocumentTitle(`Wiki · ${loc.owner}/${loc.repo}`);
  return (
    <div className={styles.Wrapper}>
      <h1 className="sr-only">
        Wiki: {loc.owner}/{loc.repo}
      </h1>
      <Blankslate spacious>
        <Blankslate.Visual>
          <BookIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading as="h2">Welcome to the {repo.name} wiki!</Blankslate.Heading>
        <Blankslate.Description>
          Wikis provide a place in your repository to lay out the roadmap of your project, show the current status, and document software better, together.
        </Blankslate.Description>
        {writable ? <Blankslate.PrimaryAction href={`#${wikiNewPath(loc)}`}>Create the first page</Blankslate.PrimaryAction> : null}
      </Blankslate>
    </div>
  );
}

function PageLoader({ base, slug, version }: { base: WikiBase; slug: string; version?: string }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const state = useAsync(() => getWikiPage(api, loc.owner, loc.repo, slug, version), [api, loc.owner, loc.repo, slug, version]);
  const missing = state.status === 'error' && isNotServed(state.error);

  // Home without a Home page: the pages list, like Gollum's fallback.
  useEffect(() => {
    if (missing && slug === 'Home' && !version) navigate(`${wikiPath(loc, '_pages')}`, { replace: true });
  }, [missing, slug, version, loc, navigate]);

  if (state.status === 'loading')
    return (
      <div className={styles.Wrapper} aria-busy="true">
        <span className="sr-only">Loading page…</span>
      </div>
    );
  if (state.status === 'error') {
    if (!missing)
      return (
        <div className={styles.Wrapper}>
          <ErrorBox error={state.error} />
        </div>
      );
    return <MissingPage slug={slug} writable={base.info.writable} />;
  }
  return <PageBody base={base} page={state.data} />;
}

function MissingPage({ slug, writable }: { slug: string; writable: boolean }) {
  const { loc } = useCurrentRepo();
  const name = slug.replace(/-/g, ' ');
  return (
    <div className={styles.Wrapper}>
      <Blankslate border spacious>
        <Blankslate.Visual>
          <FileIcon size="medium" />
        </Blankslate.Visual>
        <Blankslate.Heading as="h2">{name} not found</Blankslate.Heading>
        <Blankslate.Description>This wiki page does not exist{writable ? ' yet.' : '.'}</Blankslate.Description>
        {writable ? <Blankslate.PrimaryAction href={`#${wikiNewPath(loc, name)}`}>Create {name}</Blankslate.PrimaryAction> : null}
        <Blankslate.SecondaryAction href={`#${wikiPath(loc, '_pages')}`}>All pages</Blankslate.SecondaryAction>
      </Blankslate>
    </div>
  );
}

function PageBody({ base, page }: { base: WikiBase; page: WikiPage }) {
  const { loc } = useCurrentRepo();
  const [params] = useSearchParams();
  const writable = base.info.writable && !page.revision;
  const pages = useMemo(() => sortPages(base.pages), [base.pages]);
  const slugs = useMemo(() => new Set(base.pages.map((p) => p.slug.toLowerCase())), [base.pages]);
  const exists = useCallback((s: string) => slugs.has(s.toLowerCase()), [slugs]);
  const toc = useMemo(() => (page.format === 'markdown' ? tocFromMarkdown(page.content) : []), [page]);
  useDocumentTitle(`${page.title} · ${loc.owner}/${loc.repo} Wiki`);

  // `?h=anchor` from [[Page#anchor]] links and the sidebar table of contents.
  const h = params.get('h');
  useEffect(() => {
    if (h) requestAnimationFrame(() => scrollToHeading(h));
  }, [h, page.sha]);

  return (
    <div className={styles.Wrapper} id="wiki-wrapper">
      <div className={styles.Header}>
        <h1 className={styles.Title}>{page.title}</h1>
        <div className={styles.Actions}>
          <a href="#wiki-pages-box" className={styles.JumpLink} onClick={(e) => (e.preventDefault(), document.getElementById('wiki-pages-box')?.scrollIntoView())}>
            Jump to bottom
          </a>
          {writable ? (
            <>
              <Button as={RouterLink} to={wikiPath(loc, page.slug, '_edit')} size="small">
                Edit
              </Button>
              <Button as={RouterLink} to={wikiNewPath(loc)} size="small" variant="primary">
                New page
              </Button>
            </>
          ) : null}
        </div>
      </div>
      <div className={styles.Meta}>
        {page.updated_at ? (
          <>
            {page.author ? <AuthorLink author={page.author} /> : null} edited this page <RelativeTime date={new Date(page.updated_at)} />
            {' · '}
          </>
        ) : null}
        <RouterLink to={wikiPath(loc, page.slug, '_history')} className={styles.Underline}>
          {page.revision_count === 1 ? '1 revision' : `${page.revision_count} revisions`}
        </RouterLink>
        {page.revision ? (
          <>
            {' · '}
            viewing revision <code>{page.revision.slice(0, 7)}</code> (<RouterLink to={wikiPath(loc, page.slug)}>latest</RouterLink>)
          </>
        ) : null}
      </div>

      <div className={styles.Layout} id="wiki-content">
        <div className={styles.Main} id="wiki-body">
          <WikiMarkdown loc={loc} format={page.format} content={page.content} exists={exists} />
          <SpecialBox kind="footer" special={page.footer} writable={writable} exists={exists} />
        </div>
        <div className={styles.Rightbar}>
          <nav id="wiki-pages-box" className="mb-4" aria-labelledby="wiki-pages-box-heading">
            <WikiPagesBox loc={loc} pages={pages} current={page.slug} currentToc={toc} collapsed={Boolean(page.sidebar)} />
          </nav>
          <SpecialBox kind="sidebar" special={page.sidebar} writable={writable} exists={exists} />
          <CloneBox url={base.info.clone_url} />
        </div>
      </div>
    </div>
  );
}

export function AuthorLink({ author, className }: { author: { name: string; login?: string | null }; className?: string }) {
  return author.login ? (
    <RouterLink to={ownerPath(author.login)} className={clsx(styles.Author, className)}>
      {author.login}
    </RouterLink>
  ) : (
    <span className={clsx(styles.Author, className)}>{author.name}</span>
  );
}

/** The custom `_Sidebar` / `_Footer` box, or the dashed "Add a custom …" link when writable. */
function SpecialBox({ kind, special, writable, exists }: { kind: 'sidebar' | 'footer'; special: WikiSpecialPage | null; writable: boolean; exists: (s: string) => boolean }) {
  const { loc } = useCurrentRepo();
  const label = kind === 'sidebar' ? 'Sidebar' : 'Footer';
  const wrap = (child: React.ReactNode) => (kind === 'footer' ? <div className={styles.Footer} id="wiki-footer">{child}</div> : <div className="mb-4">{child}</div>);
  if (!special) {
    if (!writable) return null;
    return wrap(
      <RouterLink to={wikiNewPath(loc, `_${label}`)} className={styles.AddSpecial}>
        <PlusIcon className="mr-1" /> Add a custom {kind}
      </RouterLink>,
    );
  }
  return wrap(
    <div className={clsx(styles.Box, kind === 'footer' && styles.FooterBox, kind === 'footer' && styles.Shadow)}>
      <div className={clsx(styles.BoxBody, writable && styles.Writable)}>
        {writable ? (
          <RouterLink to={wikiPath(loc, special.slug, '_edit')} className={styles.EditSpecial} aria-label={`Edit ${kind}`}>
            <PencilIcon />
          </RouterLink>
        ) : null}
        <WikiMarkdown loc={loc} format={special.format} content={special.content} exists={exists} />
      </div>
    </div>,
  );
}

function CloneBox({ url }: { url: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <>
      <h3 className={styles.CloneHeading}>Clone this wiki locally</h3>
      <div className={styles.InputGroup}>
        <TextInput
          id="wiki-clone-url"
          size="small"
          className={styles.CloneInput}
          aria-label="Clone URL for this wiki"
          value={url}
          readOnly
          onFocus={(e) => e.currentTarget.select()}
        />
        <IconButton
          icon={copied ? CheckIcon : CopyIcon}
          size="small"
          aria-label="Copy to clipboard"
          onClick={() => {
            void navigator.clipboard?.writeText(url).then(() => {
              setCopied(true);
              setTimeout(() => setCopied(false), 2000);
            });
          }}
        />
      </div>
    </>
  );
}
