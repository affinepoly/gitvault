// New (no legacy source file): the legacy branches pages received `OverviewPayload` /
// `ListPayload` from the Rails controller, which split, sorted and paginated the branches on the
// server. This module rebuilds those payloads on the client from our REST API:
// `GET /branches` (all pages), `GET /commits?sha=<branch>&per_page=1` for each branch head's
// author and date. Rules kept from the legacy server: default branch first on "All" and in its
// own overview section; "Yours" = head commit authored by the signed-in user; "Active" = head
// commit newer than 3 months, "Stale" = older; newest first within each list.
import type {Client, Commit, ShortBranch} from '../../api'
import {ownerPath, treePath, type RepoLoc} from '../../app/paths'
import {STALE_AFTER_MONTHS} from './constants'
import type {Author, Branch, BranchPageType} from './types'

/** Parallel head-commit requests while building the payload. */
const CONCURRENCY = 6
/** Safety cap on `GET /branches` pages (100 branches each). */
const MAX_BRANCH_PAGES = 20

export interface BranchesPayload {
  default?: Branch
  /** Every branch, default first, then newest first. */
  all: Branch[]
}

export async function loadBranches(api: Client, loc: RepoLoc, defaultBranch: string): Promise<BranchesPayload> {
  const short: ShortBranch[] = []
  for (let page = 1; page <= MAX_BRANCH_PAGES; page++) {
    const batch = await api.branches(loc, page)
    short.push(...batch)
    if (batch.length < 100) break
  }
  const heads = await mapPool(short, CONCURRENCY, async b => {
    try {
      const {commits} = await api.commits(loc, {sha: b.name, perPage: 1})
      return commits[0]
    } catch {
      return undefined
    }
  })
  const all = sortBranches(short.map((b, i) => toBranch(loc, b, heads[i], defaultBranch)))
  return {default: all.find(b => b.isDefault), all}
}

export function toBranch(loc: RepoLoc, b: ShortBranch, head: Commit | undefined, defaultBranch: string): Branch {
  const isDefault = b.name === defaultBranch
  return {
    name: b.name,
    isDefault,
    path: treePath(loc, b.name),
    oid: b.commit.sha,
    protectedByBranchProtections: b.protected,
    authoredDate: head?.commit.author.date ?? head?.commit.committer?.date ?? '',
    author: head ? commitAuthor(head) : undefined,
    // No write API yet: nothing can be deleted or renamed from this page.
    deleteable: false,
    deleteProtected: b.protected || isDefault,
    renameable: false,
    isBeingRenamed: false,
  }
}

function commitAuthor(c: Commit): Author {
  const login = c.author?.login ?? ''
  return {
    login,
    name: c.commit.author.name,
    path: login ? ownerPath(login) : '',
    avatarUrl: c.author?.avatar_url ?? '',
  }
}

const time = (b: Branch) => (b.authoredDate ? Date.parse(b.authoredDate) : 0)

/** Default branch first, then newest head commit first, then by name. */
export function sortBranches(branches: Branch[]): Branch[] {
  return [...branches].sort(
    (a, b) => Number(b.isDefault) - Number(a.isDefault) || time(b) - time(a) || a.name.localeCompare(b.name),
  )
}

export function staleCutoff(now: Date): number {
  const d = new Date(now)
  d.setMonth(d.getMonth() - STALE_AFTER_MONTHS)
  return d.getTime()
}

/**
 * The branches of one tab, before search and pagination. "Yours" is empty without a signed-in
 * user. A branch with an unknown head date counts as stale.
 */
export function branchesFor(
  type: Exclude<BranchPageType, 'overview'>,
  payload: BranchesPayload,
  userLogin: string | undefined,
  now = new Date(),
): Branch[] {
  const cutoff = staleCutoff(now)
  const nonDefault = payload.all.filter(b => !b.isDefault)
  switch (type) {
    case 'all':
      return payload.all
    case 'yours':
      return userLogin ? nonDefault.filter(b => b.author?.login === userLogin) : []
    case 'active':
      return nonDefault.filter(b => time(b) >= cutoff)
    case 'stale':
      return nonDefault.filter(b => time(b) < cutoff)
  }
}

/** Case-insensitive substring match on the branch name (legacy `query` parameter). */
export function filterByName(branches: Branch[], query: string): Branch[] {
  const q = query.trim().toLowerCase()
  return q ? branches.filter(b => b.name.toLowerCase().includes(q)) : branches
}

async function mapPool<T, R>(items: T[], limit: number, fn: (item: T) => Promise<R>): Promise<R[]> {
  const out = new Array<R>(items.length)
  let next = 0
  const worker = async () => {
    while (next < items.length) {
      const i = next++
      out[i] = await fn(items[i] as T)
    }
  }
  await Promise.all(Array.from({length: Math.min(limit, items.length)}, worker))
  return out
}
