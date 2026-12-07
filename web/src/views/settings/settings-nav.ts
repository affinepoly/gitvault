/**
 * Repository settings navigation, from the admin branch of
 * /work/decoded/app/views/navigation/_edit_repository.html.erb (Primer::Beta::NavList with groups),
 * Settings::ActionsNavComponent and Settings::SecretsNavComponent.
 *
 * Changes: Copilot, Codespaces, Models, Drives, custom tabs, custom roles, moderation, code
 * quality, license policy and announcement entries are omitted (out of scope or no backend);
 * "Secrets and variables" lists Actions only (Codespaces is out of scope). Plan- and
 * flag-dependent items (rule insights, bypass requests) are left out like on a personal plan.
 */
import {
  AppsIcon,
  BrowserIcon,
  CodescanIcon,
  CrossReferenceIcon,
  GearIcon,
  GitBranchIcon,
  KeyAsteriskIcon,
  KeyIcon,
  MailIcon,
  NoteIcon,
  PeopleIcon,
  PlayIcon,
  RepoPushIcon,
  ServerIcon,
  TagIcon,
  WebhookIcon,
  type Icon,
} from '@primer/octicons-react';
import type { RepoLoc } from '../../app/paths';
import type { Repo } from '../../api';
import { settingsPath, settingsPaths as p } from './paths';

export interface SettingsNavItem {
  id: string;
  label: string;
  icon?: Icon;
  href?: string;
  /** Path prefixes (after `/settings`) that select this item; defaults to its own. */
  match?: string[];
  children?: SettingsNavItem[];
}

export interface SettingsNavGroup {
  title?: string;
  items: SettingsNavItem[];
}

export function settingsNav(loc: RepoLoc, repo: Repo): SettingsNavGroup[] {
  const inOrg = repo.owner?.type === 'Organization';
  return [
    { items: [{ id: 'general', label: 'General', icon: GearIcon, href: p.general(loc), match: ['transfer'] }] },
    {
      title: 'Access',
      items: [{ id: 'access', label: inOrg ? 'Collaborators and teams' : 'Collaborators', icon: PeopleIcon, href: p.access(loc) }],
    },
    {
      title: 'Code and automation',
      items: [
        { id: 'rules', label: 'Rulesets', icon: RepoPushIcon, children: [{ id: 'rulesets', label: 'Rulesets', href: p.rulesets(loc), match: ['rules'] }] },
        { id: 'branches', label: 'Branches', icon: GitBranchIcon, href: p.branches(loc), match: ['branches', 'branch_protection_rules'] },
        { id: 'tags', label: 'Tags', icon: TagIcon, href: p.tags(loc), match: ['tag_protection'] },
        {
          id: 'actions',
          label: 'Actions',
          icon: PlayIcon,
          children: [
            { id: 'actions-general', label: 'General', href: p.actions(loc), match: ['actions'] },
            { id: 'actions-runners', label: 'Runners', href: p.runners(loc), match: ['actions/runners'] },
          ],
        },
        { id: 'hooks', label: 'Webhooks', icon: WebhookIcon, href: p.hooks(loc) },
        { id: 'environments', label: 'Environments', icon: ServerIcon, href: p.environments(loc) },
        { id: 'pages', label: 'Pages', icon: BrowserIcon, href: p.pages(loc) },
        ...(inOrg ? [{ id: 'custom-properties', label: 'Custom properties', icon: NoteIcon, href: settingsPath(loc, 'custom_properties') }] : []),
      ],
    },
    {
      title: 'Security',
      items: [
        { id: 'security-analysis', label: 'Advanced Security', icon: CodescanIcon, href: p.securityAnalysis(loc) },
        { id: 'keys', label: 'Deploy keys', icon: KeyIcon, href: p.keys(loc) },
        {
          id: 'secrets',
          label: 'Secrets and variables',
          icon: KeyAsteriskIcon,
          children: [{ id: 'secrets-actions', label: 'Actions', href: p.secrets(loc), match: ['secrets/actions', 'variables/actions'] }],
        },
      ],
    },
    {
      title: 'Integrations',
      items: [
        { id: 'installations', label: 'GitVault Apps', icon: AppsIcon, href: p.installations(loc) },
        { id: 'notifications', label: 'Email notifications', icon: MailIcon, href: p.notifications(loc) },
        { id: 'key-links', label: 'Autolink references', icon: CrossReferenceIcon, href: p.autolinks(loc), match: ['key_links'] },
      ],
    },
  ];
}

/** The part of `pathname` after `/{owner}/{repo}/settings/`, without a trailing slash. */
export function settingsSubPath(pathname: string, loc: RepoLoc): string {
  const base = settingsPath(loc);
  if (!pathname.startsWith(base)) return '';
  return pathname.slice(base.length).replace(/^\/+|\/+$/g, '');
}

/**
 * Id of the selected leaf item: the one whose match prefix is the longest prefix of `sub`
 * (so `actions/runners` beats `actions`). `''` selects General.
 */
export function selectedSettingsItem(groups: SettingsNavGroup[], sub: string): string | null {
  let best: { id: string; len: number } | null = sub === '' ? { id: 'general', len: 0 } : null;
  const visit = (item: SettingsNavItem) => {
    if (item.children) return item.children.forEach(visit);
    if (!item.href) return;
    const prefixes = item.match ?? [item.href.split('/settings/')[1] ?? ''];
    for (const pre of prefixes) {
      if (!pre) continue;
      if ((sub === pre || sub.startsWith(`${pre}/`)) && (!best || pre.length > best.len)) best = { id: item.id, len: pre.length };
    }
  };
  for (const g of groups) g.items.forEach(visit);
  return best ? (best as { id: string }).id : null;
}
