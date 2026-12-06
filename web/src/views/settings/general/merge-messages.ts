/**
 * Default commit message menus of the Pull Requests settings
 * (/work/decoded/app/views/edit_repositories/admin_screen/_merge_button.html.erb), mapped to the
 * REST `merge_commit_title/message` and `squash_merge_commit_title/message` fields.
 */
import type { RepoSettings, RepoUpdate } from '../../../api/settings/repo';

export type MergeMessageOption = 'use_default_merge_title_and_body' | 'use_merge_pr_title_as_default' | 'use_merge_pr_body_as_default';
export type SquashMessageOption =
  | 'use_default_squash_title_and_body'
  | 'use_squash_pr_title_as_default'
  | 'use_squash_pr_commits_as_default'
  | 'use_squash_pr_body_as_default';

export const MERGE_MESSAGE_OPTIONS: [MergeMessageOption, string][] = [
  ['use_default_merge_title_and_body', 'Default message'],
  ['use_merge_pr_title_as_default', 'Pull request title'],
  ['use_merge_pr_body_as_default', 'Pull request title and description'],
];

export const SQUASH_MESSAGE_OPTIONS: [SquashMessageOption, string][] = [
  ['use_default_squash_title_and_body', 'Default message'],
  ['use_squash_pr_title_as_default', 'Pull request title'],
  ['use_squash_pr_commits_as_default', 'Pull request title and commit details'],
  ['use_squash_pr_body_as_default', 'Pull request title and description'],
];

/** Selected merge option, as the ERB picks it (body first, then title, else default). */
export function mergeMessageOption(r: Pick<RepoSettings, 'merge_commit_title' | 'merge_commit_message'>): MergeMessageOption {
  if (r.merge_commit_title === 'PR_TITLE' && r.merge_commit_message === 'PR_BODY') return 'use_merge_pr_body_as_default';
  if (r.merge_commit_title === 'PR_TITLE') return 'use_merge_pr_title_as_default';
  return 'use_default_merge_title_and_body';
}

export function squashMessageOption(r: Pick<RepoSettings, 'squash_merge_commit_title' | 'squash_merge_commit_message'>): SquashMessageOption {
  if (r.squash_merge_commit_title !== 'PR_TITLE') return 'use_default_squash_title_and_body';
  if (r.squash_merge_commit_message === 'PR_BODY') return 'use_squash_pr_body_as_default';
  if (r.squash_merge_commit_message === 'COMMIT_MESSAGES') return 'use_squash_pr_commits_as_default';
  return 'use_squash_pr_title_as_default';
}

export function mergeMessageUpdate(o: MergeMessageOption): RepoUpdate {
  switch (o) {
    case 'use_merge_pr_body_as_default':
      return { merge_commit_title: 'PR_TITLE', merge_commit_message: 'PR_BODY' };
    case 'use_merge_pr_title_as_default':
      return { merge_commit_title: 'PR_TITLE', merge_commit_message: 'BLANK' };
    default:
      return { merge_commit_title: 'MERGE_MESSAGE', merge_commit_message: 'PR_TITLE' };
  }
}

export function squashMessageUpdate(o: SquashMessageOption): RepoUpdate {
  switch (o) {
    case 'use_squash_pr_body_as_default':
      return { squash_merge_commit_title: 'PR_TITLE', squash_merge_commit_message: 'PR_BODY' };
    case 'use_squash_pr_commits_as_default':
      return { squash_merge_commit_title: 'PR_TITLE', squash_merge_commit_message: 'COMMIT_MESSAGES' };
    case 'use_squash_pr_title_as_default':
      return { squash_merge_commit_title: 'PR_TITLE', squash_merge_commit_message: 'BLANK' };
    default:
      return { squash_merge_commit_title: 'COMMIT_OR_PR_TITLE', squash_merge_commit_message: 'COMMIT_MESSAGES' };
  }
}

/**
 * The ERB form refuses to turn off the last merge method ("You must select at least one option").
 * Returns the warning to show, or null when the change is allowed.
 */
export function mergeMethodWarning(
  r: Pick<RepoSettings, 'allow_merge_commit' | 'allow_squash_merge' | 'allow_rebase_merge'>,
  change: Partial<Pick<RepoSettings, 'allow_merge_commit' | 'allow_squash_merge' | 'allow_rebase_merge'>>,
): string | null {
  const next = { ...r, ...change };
  if (!next.allow_merge_commit && !next.allow_squash_merge && !next.allow_rebase_merge) return 'You must select at least one option';
  return null;
}

/** Case-insensitive match of a typed confirmation against `owner/name` (legacy `case_insensitive_pattern`). */
export const confirmMatches = (typed: string, nwo: string): boolean => typed.trim().toLowerCase() === nwo.toLowerCase();
