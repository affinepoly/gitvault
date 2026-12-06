/**
 * Client and helpers for repository wikis.
 *
 * Legacy had no wiki REST API: the pages were server-rendered Rails views
 * (decoded app/views/wiki/*, `wiki#...` routes) over Gollum. The Rust domain
 * crate `crates/domain/gitvault-wikis` implements listing, read, history,
 * create, update and remove, but no HTTP route exposes it yet. The shape below
 * is the one proposed for that API (mocked in src/api/mocks/repo-tabs/wiki.ts):
 *
 *   GET    /repos/{o}/{r}/wiki                          WikiInfo
 *   GET    /repos/{o}/{r}/wiki/pages                    WikiPageSummary[] (special pages included)
 *   POST   /repos/{o}/{r}/wiki/pages                    WikiPageInput -> 201 WikiPage
 *   GET    /repos/{o}/{r}/wiki/pages/{slug}[?ref=sha]   WikiPage (with resolved _Sidebar / _Footer)
 *   PATCH  /repos/{o}/{r}/wiki/pages/{slug}             WikiPageInput + `sha` -> WikiPage (409 on edit conflict)
 *   DELETE /repos/{o}/{r}/wiki/pages/{slug}             204
 *   GET    /repos/{o}/{r}/wiki/pages/{slug}/history     WikiRevision[] (`page`, `per_page`, `Link`)
 *
 * The pure helpers follow Gollum as ported in gitvault-wikis/src/page.rs.
 */
import type { Client } from './client';
import { getPage, qs, repoBase, request, type Page } from './http';

/** `PageFormat::EDITABLE` in `FORMAT_NAMES` order, with the display names. */
export const WIKI_FORMATS = [
  ['markdown', 'Markdown'],
  ['textile', 'Textile'],
  ['rdoc', 'RDoc'],
  ['org', 'Org-mode'],
  ['creole', 'Creole'],
  ['rest', 'reStructuredText'],
  ['asciidoc', 'AsciiDoc'],
  ['mediawiki', 'MediaWiki'],
  ['pod', 'Pod'],
] as const;
export type WikiFormat = (typeof WIKI_FORMATS)[number][0] | 'roff';

export interface WikiAuthor {
  name: string;
  email?: string;
  /** The GitVault account the commit email belongs to, when known. */
  login?: string | null;
  avatar_url?: string | null;
}

export interface WikiInfo {
  /** `WikiService::writable` for the caller. */
  writable: boolean;
  /** The `<nwo>.wiki.git` clone URL. */
  clone_url: string;
  page_count: number;
}

export interface WikiPageSummary {
  title: string;
  /** URL name (`Page.to_param`). */
  slug: string;
  /** Path in the wiki repository, e.g. `Home.md`. */
  path: string;
  format: WikiFormat;
  sha: string;
  updated_at: string | null;
}

export interface WikiSpecialPage {
  slug: string;
  path: string;
  format: WikiFormat;
  content: string;
}

export interface WikiPage extends WikiPageSummary {
  content: string;
  author: WikiAuthor | null;
  revision_count: number;
  /** Set when the page was read at an older revision (`?ref=`). */
  revision?: string | null;
  sidebar: WikiSpecialPage | null;
  footer: WikiSpecialPage | null;
}

export interface WikiRevision {
  sha: string;
  message: string;
  author: WikiAuthor;
  committed_at: string;
}

export interface WikiPageInput {
  title: string;
  format: WikiFormat;
  content: string;
  message?: string;
  /** PATCH only: the revision the edit started from (edit-conflict check, legacy `wiki-current-version`). */
  sha?: string;
}

const wikiBase = (owner: string, repo: string) => `${repoBase(owner, repo)}/wiki`;
const pageUrl = (owner: string, repo: string, slug: string) => `${wikiBase(owner, repo)}/pages/${encodeURIComponent(slug)}`;

export const getWikiInfo = (api: Client, owner: string, repo: string): Promise<WikiInfo> => api.get(wikiBase(owner, repo));
export const listWikiPages = (api: Client, owner: string, repo: string): Promise<WikiPageSummary[]> => api.get(`${wikiBase(owner, repo)}/pages`);
export const getWikiPage = (api: Client, owner: string, repo: string, slug: string, ref?: string): Promise<WikiPage> =>
  api.get(pageUrl(owner, repo, slug) + qs({ ref }));
export const listWikiRevisions = (api: Client, owner: string, repo: string, slug: string, page = 1): Promise<Page<WikiRevision>> =>
  getPage(api, `${pageUrl(owner, repo, slug)}/history${qs({ page, per_page: 30 })}`);

// Writes go through `request`, which drops the GET cache on success.
export const createWikiPage = async (api: Client, owner: string, repo: string, input: WikiPageInput): Promise<WikiPage> =>
  (await request<WikiPage>(api, 'POST', `${wikiBase(owner, repo)}/pages`, input)).data;
export const updateWikiPage = async (api: Client, owner: string, repo: string, slug: string, input: WikiPageInput): Promise<WikiPage> =>
  (await request<WikiPage>(api, 'PATCH', pageUrl(owner, repo, slug), input)).data;
export async function deleteWikiPage(api: Client, owner: string, repo: string, slug: string): Promise<void> {
  await request<undefined>(api, 'DELETE', pageUrl(owner, repo, slug));
}

// ---- Gollum naming (gitvault-wikis/src/page.rs) ----

/** `Page.cname`: whitespace, `/`, `<`, `>` and `+` replaced by `sub`. */
export const cname = (name: string, sub = '-'): string => name.replace(/[\s/<>+]/gu, sub);

/** The URL name of a page title or path (`Page.to_param` over the bare name). */
export const toParam = (nameOrPath: string): string => cname(bareName(nameOrPath));

/** `Page.bare_name`: basename without extension (only a real `.ext`, Ruby `File.extname`). */
export function bareName(path: string): string {
  const base = path.replace(/\/+$/, '').split('/').pop() ?? path;
  const i = base.lastIndexOf('.');
  return i <= 0 || i === base.length - 1 ? base : base.slice(0, i);
}

/** Display title from a slug or path: `-` reads as a space (`Page.stripped_name`); U+2010 is a kept hyphen. */
export const titleFromSlug = (slugOrPath: string): string => bareName(slugOrPath).replace(/-/g, ' ').replace(/‐/g, '-');

/** `WIKI_SIDEBAR` / `WIKI_FOOTER`: `_sidebar` / `_footer` anywhere in the name, any case. */
export const isSidebar = (name: string): boolean => name.toLowerCase().includes('_sidebar');
export const isFooter = (name: string): boolean => name.toLowerCase().includes('_footer');
/** `special_page?`: names starting with `_` are not listed as pages. */
export const isSpecialPage = (name: string): boolean => bareName(name).startsWith('_');

/** `PagesCollection#name_match?`: does a link name refer to this page path? */
export function nameMatches(name: string, pagePath: string): boolean {
  const wanted = cname(name).toLowerCase();
  const base = bareName(pagePath);
  return cname(base, '_').toLowerCase() === wanted || cname(base, '-').toLowerCase() === wanted;
}

/** Legacy `Wiki::PagesView#pages`: Home first, then by title, case-insensitive; special pages hidden. */
export function sortPages<T extends { title: string; path: string }>(pages: readonly T[]): T[] {
  const key = (p: T) => (/^home$/i.test(p.title) ? '' : p.title.toLowerCase());
  return pages.filter((p) => !isSpecialPage(p.path)).sort((a, b) => (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0));
}

// ---- Gollum [[links]] ----

/**
 * Rewrite Gollum internal links to Markdown links before rendering:
 * `[[Page Name]]`, `[[Link text|Page Name]]` and `[[Page Name#anchor]]`. Code spans and fenced
 * blocks are left alone. Image links (`[[logo.png]]`) become plain Markdown images. Links to pages
 * that do not exist get `absent` so the renderer can style them (Gollum adds `class="absent"`).
 */
export function rewriteWikiLinks(markdown: string, href: (slug: string, anchor: string) => string, exists?: (slug: string) => boolean): string {
  const out: string[] = [];
  let fence: string | null = null;
  for (const line of markdown.split('\n')) {
    const f = /^\s{0,3}(`{3,}|~{3,})/.exec(line);
    if (f) {
      const mark = f[1] ?? '';
      if (fence === null) fence = mark[0] ?? null;
      else if (mark[0] === fence) fence = null;
      out.push(line);
      continue;
    }
    if (fence !== null) {
      out.push(line);
      continue;
    }
    // Split on inline code spans and only rewrite outside them.
    out.push(
      line
        .split(/(`+[^`]*`+)/)
        .map((part, i) => (i % 2 === 1 ? part : part.replace(/\[\[([^\]|]+?)(?:\|([^\]]+?))?\]\]/g, (_m, a: string, b?: string) => linkFor(a, b))))
        .join(''),
    );
  }
  return out.join('\n');

  function linkFor(a: string, b: string | undefined): string {
    const text = a.trim();
    const target = (b ?? a).trim();
    if (/\.(png|jpe?g|gif|svg|webp)$/i.test(target)) return `![${escapeText(b === undefined ? '' : text)}](${target})`;
    if (/^[a-z][a-z0-9+.-]*:\/\//i.test(target)) return `[${escapeText(text)}](${target})`;
    const hash = target.indexOf('#');
    const name = hash >= 0 ? target.slice(0, hash) : target;
    const anchor = hash >= 0 ? target.slice(hash + 1) : '';
    const slug = cname(name.trim());
    const url = href(slug, anchor);
    const title = exists && !exists(slug) ? ' "absent"' : '';
    return `[${escapeText(text)}](<${url}>${title})`;
  }
}

const escapeText = (s: string) => s.replace(/([[\]\\])/g, '\\$1');

// ---- Table of contents (legacy wiki/_toc: headings with their anchors and levels) ----

export interface TocEntry {
  level: number;
  text: string;
  anchor: string;
}

/** GitHub-style heading anchor: lower case, punctuation dropped, spaces to `-`. */
export const headingAnchor = (text: string): string =>
  text
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, '')
    .replace(/\s/g, '-');

/** Unique anchors in document order (`foo`, `foo-1`, ...), like the server renderer. */
export class AnchorSlugger {
  private seen = new Map<string, number>();
  slug(text: string): string {
    const base = headingAnchor(text);
    const n = this.seen.get(base);
    this.seen.set(base, (n ?? -1) + 1);
    return n === undefined ? base : `${base}-${n + 1}`;
  }
}

/** Plain text of a Markdown heading line (links, emphasis and code marks stripped). */
export const headingText = (s: string): string =>
  s
    .replace(/\s#+\s*$/, '')
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/[*_`~]/g, '')
    .trim();

/** ATX headings outside fenced code. Levels are relative to the top level (legacy indents by 12px per level). */
export function tocFromMarkdown(markdown: string): TocEntry[] {
  const raw: { level: number; text: string }[] = [];
  let fence: string | null = null;
  for (const line of markdown.split('\n')) {
    const f = /^\s{0,3}(`{3,}|~{3,})/.exec(line);
    if (f) {
      const c = f[1]?.[0] ?? null;
      fence = fence === null ? c : c === fence ? null : fence;
      continue;
    }
    if (fence !== null) continue;
    const m = /^\s{0,3}(#{1,6})\s+(.+)$/.exec(line);
    if (m) raw.push({ level: (m[1] ?? '#').length, text: headingText(m[2] ?? '') });
  }
  const top = Math.min(...raw.map((r) => r.level));
  const slugger = new AnchorSlugger();
  return raw.filter((r) => r.text).map((r) => ({ level: r.level - top, text: r.text, anchor: slugger.slug(r.text) }));
}

/** The wiki clone URL for a repository clone URL (`x.git` -> `x.wiki.git`). */
export const wikiCloneUrl = (repoCloneUrl: string): string => repoCloneUrl.replace(/(\.git)?$/, '.wiki.git');
