import {
  ChevronRightIcon,
  CodeIcon,
  FileDirectoryFillIcon,
  FileIcon,
  FileSubmoduleIcon,
  GitBranchIcon,
  GitCommitIcon,
  GitCompareIcon,
  HistoryIcon,
  LockIcon,
  MoonIcon,
  RepoIcon,
  ShieldIcon,
  SunIcon,
  TagIcon,
  type Icon as OcticonComponent,
} from '@primer/octicons-react';

/** The Octicons the views use, keyed by their Octicon names (as in the legacy code). */
const ICONS = {
  repo: RepoIcon,
  lock: LockIcon,
  code: CodeIcon,
  'git-branch': GitBranchIcon,
  tag: TagIcon,
  'git-compare': GitCompareIcon,
  'git-commit': GitCommitIcon,
  file: FileIcon,
  'file-directory': FileDirectoryFillIcon,
  'file-submodule': FileSubmoduleIcon,
  shield: ShieldIcon,
  'chevron-right': ChevronRightIcon,
  history: HistoryIcon,
  sun: SunIcon,
  moon: MoonIcon,
} satisfies Record<string, OcticonComponent>;

export type IconName = keyof typeof ICONS;

/** Decorative icon (hidden from assistive tech). Pass a label to make it meaningful. */
export function Icon({ name, label }: { name: IconName; label?: string }) {
  const Svg = ICONS[name];
  return <Svg className={`icon icon-${name}`} aria-label={label} aria-hidden={label ? undefined : true} />;
}
