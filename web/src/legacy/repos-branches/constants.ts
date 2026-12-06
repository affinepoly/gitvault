// Ported from legacy packages/repos-branches/constants.ts: unchanged except that `href` is now
// the tab's view segment (`''` for the overview), fed to `branchesPath` from app/paths.ts, and
// the page sizes the legacy server applied are declared here.
import type {BranchPage} from './types'

export const BRANCH_PAGES: BranchPage[] = [
  {
    type: 'overview',
    title: 'Overview',
    href: '',
  },
  {
    type: 'yours',
    title: 'Yours',
    href: 'yours',
    onlyShowForPushUsers: true,
  },
  {
    type: 'active',
    title: 'Active',
    href: 'active',
  },
  {
    type: 'stale',
    title: 'Stale',
    href: 'stale',
  },
  {
    type: 'all',
    title: 'All',
    href: 'all',
  },
]

/** Rows per page on the list tabs (legacy server default). */
export const BRANCHES_PER_PAGE = 20
/** Rows per section on the overview (legacy server default). */
export const OVERVIEW_SECTION_SIZE = 5
/** A branch whose head commit is older than this is stale (legacy: 3 months). */
export const STALE_AFTER_MONTHS = 3
