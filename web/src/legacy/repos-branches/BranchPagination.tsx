// Ported from legacy packages/repos-branches/components/BranchPagination.tsx. Changed: the page
// numbers come from props (legacy read `current_page`/`has_more` from the route payload; we
// paginate on the client), react-router `useSearchParams`, and an `hrefBuilder` so the page links
// are valid hash routes (Primer's default `#2` would leave the app).
import {Pagination} from '@primer/react'
import {useLocation, useSearchParams} from 'react-router-dom'

export default function BranchPagination({
  className,
  currentPage,
  hasMore,
}: {
  className?: string
  currentPage: number
  hasMore: boolean
}) {
  const [searchParams, setSearchParams] = useSearchParams()
  const {pathname} = useLocation()
  const pageCount = hasMore ? currentPage + 1 : currentPage

  if (currentPage === 1 && pageCount === 1) {
    return null
  }

  const hrefFor = (page: number) => {
    const next = new URLSearchParams(searchParams)
    next.set('page', `${page}`)
    return `#${pathname}?${next.toString()}`
  }

  return (
    <div className={className}>
      <Pagination
        pageCount={pageCount}
        currentPage={currentPage}
        hrefBuilder={hrefFor}
        onPageChange={(e, newPage) => {
          e.preventDefault()
          if (currentPage !== newPage) {
            const next = new URLSearchParams(searchParams)
            next.set('page', `${newPage}`)
            setSearchParams(next)
          }
        }}
        showPages={false}
      />
    </div>
  )
}
