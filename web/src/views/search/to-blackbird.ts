/**
 * REST search items → the legacy blackbird result shapes rendered by the
 * imported result components. REST returns no highlights, so `hl_*` fields
 * are built here: the text is HTML-escaped and the free-text query words are
 * wrapped in `<em>` (SearchMatchText splits on those markers and renders text).
 */
import type { IssueSearchItem, UserSearchItem } from '../../api/search';
import { repoFromUrl } from '../../api/search';
import { str } from '../../api/shape';
import type { Repository } from '../../api/users';
import type { IssueResultItem, RepositoryResultItem, UserResult } from '../../legacy/blackbird-search/types/blackbird-types';
import type { SafeHTMLString } from '../../legacy/shims/safe-html';
import { tokenizeQuery } from '../../legacy/shims/filter-query';
import { languageColor } from '../shared/languages';
import { repoTypeLabel } from '../shared/repository-item';

const escapeHtml = (s: string) => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');
const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** Free-text words of a search query (qualifiers dropped). */
export function queryWords(q: string): string[] {
  return tokenizeQuery(q)
    .filter((s) => s.type === 'text')
    .flatMap((s) => (s.type === 'text' ? s.value.split(/\s+/) : []))
    .map((w) => w.replace(/^"|"$/g, ''))
    .filter((w) => w.length > 1);
}

export function highlight(text: string, words: string[]): SafeHTMLString {
  const escaped = escapeHtml(text);
  if (!words.length) return escaped as SafeHTMLString;
  const re = new RegExp(`(${words.map((w) => escapeRe(escapeHtml(w))).join('|')})`, 'gi');
  return escaped.replace(re, '<em>$1</em>') as SafeHTMLString;
}

const truncate = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);

function repoRef(id: number | string, owner: { login: string; id: number; avatar_url?: string }, name: string, updated: string) {
  // `development_avatar` is the legacy override of the `/{owner}.png` avatar URL; REST gives the real one.
  return { repository: { id: String(id), name, owner_id: String(owner.id), owner_login: owner.login, updated_at: updated, development_avatar: owner.avatar_url } };
}

export function toRepositoryResult(r: Repository, words: string[]): RepositoryResultItem {
  return {
    archived: r.archived,
    color: languageColor(r.language ?? '') ?? '',
    followers: r.stargazers_count,
    has_funding_file: false,
    hl_name: highlight(r.full_name, words),
    hl_trunc_description: highlight(truncate(r.description ?? '', 240), words),
    name: r.full_name,
    language: r.language ?? '',
    mirror: Boolean(r.mirror_url),
    owned_by_organization: r.owner.type === 'Organization',
    public: !r.private,
    repo: repoRef(r.id, r.owner, r.name, r.pushed_at ?? r.updated_at),
    sponsorable: false,
    // REST search does not say whether the viewer starred the repository.
    starred_by_current_user: false,
    topics: r.topics ?? [],
    type: repoTypeLabel(r),
  };
}

export function toIssueResult(i: IssueSearchItem, words: string[]): IssueResultItem {
  const { owner, name } = repoFromUrl(i.repository_url);
  const isPr = Boolean(i.pull_request);
  return {
    author_name: i.user.login,
    author_avatar_url: i.user.avatar_url,
    id: i.id,
    issue: { issue: { pull_request_id: isPr ? i.id : null } },
    repo: repoRef(i.repository_url, { login: owner, id: 0 }, name, i.updated_at),
    labels: i.labels.map((l) => escapeHtml(l.name) as SafeHTMLString),
    num_comments: i.comments,
    number: i.number,
    state: i.state,
    state_reason: i.state_reason ?? undefined,
    hl_title: highlight(i.title, words),
    hl_text: highlight(truncate(str(i.body).replace(/\s+/g, ' ').trim(), 240), words),
    created: i.created_at,
    reviewable_state: i.draft ? 'draft' : 'ready',
    merged: Boolean(i.pull_request?.merged_at),
  };
}

export function toUserResult(u: UserSearchItem & { bio?: string | null; location?: string | null; public_repos?: number; followers?: number }, words: string[], viewer: string | undefined): UserResult {
  return {
    avatar_url: u.avatar_url,
    hl_login: highlight(u.login, words),
    hl_name: u.name ? highlight(u.name, words) : undefined,
    hl_profile_bio: u.bio ? highlight(u.bio, words) : undefined,
    followed_by_current_user: false,
    id: String(u.id),
    is_current_user: u.login === viewer,
    location: u.location ?? '',
    login: u.login,
    display_login: u.login,
    repos: u.public_repos ?? 0,
    followers: u.followers ?? 0,
    name: u.name ?? undefined,
    profile_bio: u.bio ?? undefined,
    sponsorable: false,
  };
}
