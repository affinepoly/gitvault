/**
 * REST repository → legacy `RepositoryItem` (the shape ReposList renders),
 * plus the client-side filtering and sorting the legacy list pages did on the
 * server (`q` with free text and `sort:`), since the REST list endpoints only
 * page and sort by a few keys.
 */
import { arr, str } from '../../api/shape';
import type { Repository } from '../../api/users';
import type { RepositoryItem } from '../../legacy/repos-list/types/repository-item';
import { tokenizeQuery } from '../../legacy/shims/filter-query';
import { languageColor } from './languages';

/** Legacy visibility label text ("Public", "Private archive", "Public template", ...). */
export function repoTypeLabel(r: Repository): string {
  const vis = r.visibility ? r.visibility[0]!.toUpperCase() + r.visibility.slice(1) : r.private ? 'Private' : 'Public';
  if (r.archived) return `${vis} archive`;
  if (r.is_template) return `${vis} template`;
  if (r.mirror_url) return `${vis} mirror`;
  return vis;
}

export function toRepositoryItem(r: Repository): RepositoryItem {
  return {
    name: r.name,
    owner: r.owner.login,
    type: repoTypeLabel(r),
    description: r.description ?? '',
    isFork: r.fork,
    isAdminableByUser: Boolean(r.permissions?.admin),
    primaryLanguage: r.language ? { name: r.language, color: languageColor(r.language) ?? '' } : null,
    license: r.license?.spdx_id && r.license.spdx_id !== 'NOASSERTION' ? r.license.spdx_id : (r.license?.name ?? null),
    allTopics: arr<string>(r.topics),
    forksCount: r.forks_count,
    starsCount: r.stargazers_count,
    // `open_issues_count` counts issues and pull requests together; legacy shows them apart.
    issueCount: null,
    pullRequestCount: null,
    // Legacy: "Updated {pushed_at}" once pushed to, else "Created {created_at}".
    lastUpdated: { hasBeenPushedTo: Boolean(r.pushed_at), timestamp: r.pushed_at ?? r.created_at },
    // No participation endpoint: an empty series hides the sparkline.
    participation: [],
  };
}

export type RepoTypeFilter = 'all' | 'public' | 'private' | 'source' | 'fork' | 'archived' | 'mirror' | 'template';

export function matchesType(r: Repository, type: RepoTypeFilter | string): boolean {
  switch (type) {
    case 'public':
      return !r.private && !r.archived;
    case 'private':
      return r.private && !r.archived;
    case 'source':
      return !r.fork && !r.mirror_url && !r.archived;
    case 'fork':
      return r.fork && !r.archived;
    case 'archived':
      return r.archived;
    case 'mirror':
      return Boolean(r.mirror_url);
    case 'template':
      return Boolean(r.is_template) && !r.archived;
    default:
      return true;
  }
}

/**
 * Apply a legacy repository filter query: free text matches name, description
 * and topics; `language:`, `topic:`, `visibility:`, `archived:`, `fork:`,
 * `template:` and `sort:` are understood.
 */
export function filterRepositories(repos: Repository[], query: string): Repository[] {
  const segs = tokenizeQuery(query);
  const words = segs.filter((s) => s.type === 'text').map((s) => (s.type === 'text' ? s.value.toLowerCase() : ''));
  let out = repos.filter((r) => {
    for (const s of segs) {
      if (s.type !== 'filter') continue;
      const vals = s.values.map((v) => v.toLowerCase());
      let ok = true;
      if (s.key === 'language') ok = vals.includes((r.language ?? '').toLowerCase());
      else if (s.key === 'topic') ok = vals.some((v) => arr(r.topics).includes(v));
      else if (s.key === 'visibility') ok = vals.includes(r.visibility ?? (r.private ? 'private' : 'public'));
      else if (s.key === 'archived') ok = vals.includes(String(r.archived));
      else if (s.key === 'fork') ok = vals.includes(String(r.fork)) || (vals.includes('only') && r.fork);
      else if (s.key === 'template') ok = vals.includes(String(Boolean(r.is_template)));
      else if (s.key === 'mirror') ok = vals.includes(String(Boolean(r.mirror_url)));
      if (s.isNegated) ok = !ok;
      if (!ok) return false;
    }
    const hay = `${str(r.name)} ${str(r.description)} ${arr(r.topics).join(' ')}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
  const sort = segs.find((s) => s.type === 'filter' && s.key === 'sort');
  const [field = 'updated', dir] = (sort?.type === 'filter' ? (sort.values[0] ?? '') : '').split(/-(?=asc$|desc$)/);
  const key = field || 'updated';
  out = [...out].sort((a, b) => {
    if (key === 'name') return a.name.localeCompare(b.name);
    if (key === 'stars') return b.stargazers_count - a.stargazers_count;
    return (b.pushed_at ?? b.updated_at).localeCompare(a.pushed_at ?? a.updated_at);
  });
  const defaultAsc = key === 'name';
  if ((dir === 'asc') !== defaultAsc && dir) out.reverse();
  return out;
}
