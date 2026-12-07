/**
 * Extension points of the app frame: the items the top bar, the create menu and the user menu
 * show. Feature folders add entries here (see web/README.md, "App frame"). Paths are router paths
 * (without `#`); `{login}` is replaced with the signed-in user's login.
 * Defaults follow the legacy GlobalNavBarItems, GlobalCreateMenu and GlobalNavUserMenu.
 */
import {
  GearIcon,
  GitPullRequestIcon,
  IssueOpenedIcon,
  OrganizationIcon,
  PersonIcon,
  ProjectIcon,
  RepoIcon,
  RepoPushIcon,
  StarIcon,
  type Icon,
} from '@primer/octicons-react';

export interface NavItem {
  key: string;
  label: string;
  href: string;
  icon: Icon;
}

/** Icon links at the right of the top bar (legacy `GlobalNavBarItems`). */
export const globalNavLinks: NavItem[] = [
  { key: 'issues', label: 'Your issues', href: '/issues', icon: IssueOpenedIcon },
  { key: 'pulls', label: 'Your pull requests', href: '/pulls', icon: GitPullRequestIcon },
  { key: 'repos', label: 'Your repositories', href: '/{login}?tab=repositories', icon: RepoIcon },
];

/** Groups of the "Create new…" menu; a divider separates groups. */
export const createMenuGroups: NavItem[][] = [
  [
    { key: 'new-issue', label: 'New issue', href: '/new/issue', icon: IssueOpenedIcon },
    { key: 'new-repo', label: 'New repository', href: '/new', icon: RepoIcon },
    { key: 'import-repo', label: 'Import repository', href: '/new/import', icon: RepoPushIcon },
  ],
  [
    { key: 'new-org', label: 'New organization', href: '/account/organizations/new', icon: OrganizationIcon },
    { key: 'new-project', label: 'New project', href: '/new/project', icon: ProjectIcon },
  ],
];

/** Groups of the user menu drawer; sign out and the colour mode switch are added by the frame. */
export const userMenuGroups: NavItem[][] = [
  [
    { key: 'profile', label: 'Your profile', href: '/{login}', icon: PersonIcon },
    { key: 'repositories', label: 'Your repositories', href: '/{login}?tab=repositories', icon: RepoIcon },
    { key: 'stars', label: 'Your stars', href: '/{login}?tab=stars', icon: StarIcon },
  ],
  [{ key: 'settings', label: 'Settings', href: '/settings/security', icon: GearIcon }],
];

export const withLogin = (href: string, login: string | undefined) => href.replace('{login}', encodeURIComponent(login ?? ''));
