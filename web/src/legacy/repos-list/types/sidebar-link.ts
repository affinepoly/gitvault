// Legacy source: packages/saved-views/types.ts (only `SidebarLink`, the icon map entries the
// repository sidebars use, and `getIconComponent` / `getIconColorClassName`).
import {
  ArchiveIcon,
  BookmarkIcon,
  GearIcon,
  HomeIcon,
  LinkIcon,
  OrganizationIcon,
  PeopleIcon,
  RepoForkedIcon,
  RepoIcon,
  RepoLockedIcon,
  RepoTemplateIcon,
  type Icon,
} from '@primer/octicons-react'

export interface SidebarLink {
  id: string
  name: string
  searchType: string
  query: string
  icon: string
  color: string
  source: 'predefined' | 'user'
  path?: string
}

const iconMap: Record<string, Icon> = {
  archive: ArchiveIcon,
  bookmark: BookmarkIcon,
  gear: GearIcon,
  home: HomeIcon,
  link: LinkIcon,
  organization: OrganizationIcon,
  people: PeopleIcon,
  repo: RepoIcon,
  repo_forked: RepoForkedIcon,
  repo_locked: RepoLockedIcon,
  repo_template: RepoTemplateIcon,
}

export function getIconComponent(name: string | undefined): Icon {
  return iconMap[name?.toLowerCase() ?? ''] ?? BookmarkIcon
}

const colorMap: Record<string, string> = {
  gray: 'color-fg-muted',
  blue: 'color-fg-accent',
  green: 'color-fg-success',
  orange: 'color-fg-severe',
  red: 'color-fg-danger',
  pink: 'color-fg-sponsors',
  purple: 'color-fg-done',
}

export function getIconColorClassName(color: string | undefined): string {
  return colorMap[color?.toLowerCase() ?? ''] ?? 'color-fg-muted'
}
