// Legacy source: packages/blackbird-search/hooks/use-search-result-counts.ts (types only; the
// counts come from the REST search endpoints' `total_count`, see views/search).
import type {Icon} from '@primer/octicons-react'

import type {CountMode} from '../../count/Count'
import type {SearchResultsType} from '../types/blackbird-types'

export interface SearchKind {
  name: SearchResultsType
  readableNamePlural: string
  icon: Icon
}

export interface ResultCount {
  total: number
  mode: CountMode
  final: boolean
  error: boolean
}

export type SearchKindCount = SearchKind & ResultCount
