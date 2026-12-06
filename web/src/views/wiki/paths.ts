/** Wiki routes under `/{owner}/{repo}/wiki` (legacy `wiki#...` web routes, decoded config/routes.rb). */
import { repoPath, type RepoLoc } from '../../app/paths';

const seg = encodeURIComponent;

/** `/wiki`, `/wiki/{slug}`, `/wiki/{slug}/{sub}` (sub: `_edit`, `_history` or a revision). */
export const wikiPath = (loc: RepoLoc, slug?: string, sub?: string): string =>
  `${repoPath(loc)}/wiki${slug ? `/${seg(slug)}` : ''}${sub ? `/${seg(sub)}` : ''}`;
export const wikiPagesPath = (loc: RepoLoc) => `${repoPath(loc)}/wiki/_pages`;
/** `wiki/_new`, optionally with a page name (legacy `new_wiki_path(wiki: {name:})`). */
export const wikiNewPath = (loc: RepoLoc, name?: string) => `${repoPath(loc)}/wiki/_new${name ? `?name=${seg(name)}` : ''}`;
/** A full `#/…` link to a page, with a heading anchor as `?h=` (a second `#` would break hash routing). */
export const wikiHref = (loc: RepoLoc, slug: string, anchor = ''): string => `#${wikiPath(loc, slug)}${anchor ? `?h=${seg(anchor)}` : ''}`;
