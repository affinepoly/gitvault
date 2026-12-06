/*
 * Branches page (`/{owner}/{repo}/branches[/{view}]`), the entry of the legacy
 * packages/repos-branches app (repos-branches.ts routes + App.tsx). Legacy got one JSON payload
 * per route from Rails; here the branches and each head commit are loaded once from the REST API
 * (see legacy/repos-branches/data.ts), then split into the Overview / Yours / Active / Stale /
 * All payloads, filtered by `?query=` and paginated by `?page=` on the client. Ahead/behind
 * counts load per shown branch afterwards (use-deferred-metadata.ts).
 */
import {useMemo, useState} from 'react'
import {useParams, useSearchParams} from 'react-router-dom'
import {useApi} from '../app/ApiContext'
import {useCurrentRepo} from '../repos/RepoContext'
import {Async, useAsync} from '../components/common'
import {App} from '../legacy/repos-branches/App'
import Layout from '../legacy/repos-branches/Layout'
import {List, type ListPayload} from '../legacy/repos-branches/List'
import {Overview, type OverviewPayload} from '../legacy/repos-branches/Overview'
import {BRANCHES_PER_PAGE, OVERVIEW_SECTION_SIZE} from '../legacy/repos-branches/constants'
import {branchesFor, filterByName, loadBranches, type BranchesPayload} from '../legacy/repos-branches/data'
import type {Author, BranchPageType} from '../legacy/repos-branches/types'
import {ownerPath} from '../app/paths'
import {NotFound} from './NotFound'

const LIST_VIEWS = ['yours', 'active', 'stale', 'all'] as const
type ListView = (typeof LIST_VIEWS)[number]
const isListView = (v: string): v is ListView => (LIST_VIEWS as readonly string[]).includes(v)

export function BranchesView() {
  const {view} = useParams()
  const {loc, repo} = useCurrentRepo()
  const {api, user} = useApi()
  const [version, setVersion] = useState(0)
  const state = useAsync(() => loadBranches(api, loc, repo.default_branch), [api, loc, repo.default_branch, version])

  const currentUser = useMemo<Author | undefined>(
    () =>
      user
        ? {login: user.login, name: user.name ?? user.login, path: ownerPath(user.login), avatarUrl: user.avatar_url ?? ''}
        : undefined,
    [user],
  )
  // Legacy hides "Yours" and "New branch" from users without push access.
  const canPush = repo.permissions?.push ?? true

  if (view !== undefined && !isListView(view)) return <NotFound />
  const selected: BranchPageType = view ?? 'overview'

  return (
    <App currentUser={currentUser} currentUserCanPush={canPush} reload={() => setVersion(v => v + 1)}>
      {state.status === 'ok' ? (
        <BranchesPage view={view} payload={state.data} userLogin={currentUser?.login} />
      ) : (
        <Layout selectedPage={selected}>
          <Async state={state} label="Loading branches…">
            {() => null}
          </Async>
        </Layout>
      )}
    </App>
  )
}

function BranchesPage({view, payload, userLogin}: {view?: ListView; payload: BranchesPayload; userLogin?: string}) {
  const [searchParams] = useSearchParams()
  const query = searchParams.get('query') ?? ''
  const page = Math.max(1, Number.parseInt(searchParams.get('page') ?? '1', 10) || 1)

  const overview = useMemo<OverviewPayload>(() => {
    const yours = branchesFor('yours', payload, userLogin)
    const active = branchesFor('active', payload, userLogin)
    return {
      branches: {
        default: payload.default,
        yours: yours.slice(0, OVERVIEW_SECTION_SIZE),
        active: active.slice(0, OVERVIEW_SECTION_SIZE),
      },
      hasMore: {yours: yours.length > OVERVIEW_SECTION_SIZE, active: active.length > OVERVIEW_SECTION_SIZE},
    }
  }, [payload, userLogin])

  const list = useMemo<ListPayload | undefined>(() => {
    if (!view) return undefined
    const matching = filterByName(branchesFor(view, payload, userLogin), query)
    const start = (page - 1) * BRANCHES_PER_PAGE
    return {
      current_page: page,
      per_page: BRANCHES_PER_PAGE,
      has_more: matching.length > start + BRANCHES_PER_PAGE,
      branches: matching.slice(start, start + BRANCHES_PER_PAGE),
    }
  }, [view, payload, userLogin, query, page])

  if (!view || !list) return <Overview payload={overview} />

  const emptyState =
    view === 'yours' && !userLogin
      ? {
          heading: 'No branches',
          description: 'Your branches cannot be listed because the signed-in user is not known yet.',
        }
      : undefined
  return <List type={view} payload={list} emptyState={emptyState} />
}
