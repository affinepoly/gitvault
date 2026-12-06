// Legacy source: packages/repos-list/utils/sorting-options.ts (internal imports rewritten to local paths).
import type {OrderOptions} from '../../dashboard-sorting-dropdown/SortingDropdown'
import {PersonIcon, RepoPushIcon, StarIcon, TypographyIcon} from '@primer/octicons-react'

export const defaultSortingOptions: Record<string, OrderOptions> = {
  updated: {label: 'Last pushed', defaultDirection: 'desc', icon: RepoPushIcon},
  name: {label: 'Name', defaultDirection: 'asc', icon: TypographyIcon},
  stars: {label: 'Stars', defaultDirection: 'desc', icon: StarIcon},
}

export const sortingOptionsWithRelevance: Record<string, OrderOptions> = {
  relevance: {label: 'Relevance', defaultDirection: 'desc', icon: PersonIcon},
  ...defaultSortingOptions,
}
