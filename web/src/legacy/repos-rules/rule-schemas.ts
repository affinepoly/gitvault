// Added in the port (no legacy file): the rule schemas the Rails route payload sent as
// `ruleSchemas`. Display names, descriptions and fields come from the Ruby rule classes
// (/work/decoded/packages/branch_protections/app/models/rule_engine/rules/*.rb); only the rules
// and fields the GitVault server validates are listed (crates/api/gitvault-api-protection
// schema.rs `rule_schema`), in the order the legacy page showed them.
import type {RuleSchema, RulesetTarget, SchemaField} from '../repos-rules-types/rules-types'

const bool = (name: string, display_name: string, description: string, required = true): SchemaField => ({
  name,
  display_name,
  description,
  required,
  beta: false,
  type: 'boolean',
})

const int = (
  name: string,
  display_name: string,
  description: string,
  allowed_range: string,
  default_value?: number,
  ui_prefer_dropdown?: boolean,
): SchemaField => ({
  name,
  display_name,
  description,
  required: true,
  beta: false,
  type: 'integer',
  allowed_range,
  default_value,
  ui_prefer_dropdown,
})

const noParams = (type: string, displayName: string, description: string): RuleSchema => ({
  type,
  displayName,
  description,
  beta: false,
  parameterSchema: {name: type, fields: []},
})

const OPERATORS = [
  {type: 'starts_with', displayName: 'start with a matching pattern'},
  {type: 'ends_with', displayName: 'end with a matching pattern'},
  {type: 'contains', displayName: 'contain a matching pattern'},
  {type: 'regex', displayName: 'match a given regex pattern'},
]

const metadata = (type: string, displayName: string, propertyDescription: string): RuleSchema => ({
  type,
  displayName,
  description: '',
  beta: false,
  parameterSchema: {
    name: type,
    fields: [
      {name: 'name', display_name: 'Name', description: 'How this rule will appear to users.', required: false, beta: false, type: 'string'},
      bool('negate', 'Negate', 'If true, the rule will fail if the pattern matches.', false),
      {
        name: 'operator',
        display_name: 'Operator',
        description: 'The operator to use for matching.',
        required: true,
        beta: false,
        type: 'string',
        allowed_values: OPERATORS.map(o => o.type),
      },
      {name: 'pattern', display_name: 'Pattern', description: 'The pattern to match with.', required: true, beta: false, type: 'string'},
    ],
  },
  metadataPatternSchema: {supportedOperators: OPERATORS, propertyDescription},
})

const CREATION = noParams('creation', 'Restrict creations', 'Only allow users with bypass permission to create matching refs.')
const UPDATE: RuleSchema = {
  type: 'update',
  displayName: 'Restrict updates',
  description: 'Only allow users with bypass permission to update matching refs.',
  beta: false,
  parameterSchema: {
    name: 'update',
    fields: [bool('update_allows_fetch_and_merge', 'Allow fork syncing', 'Branch can pull changes from its upstream repository')],
  },
}
const DELETION = noParams('deletion', 'Restrict deletions', 'Only allow users with bypass permissions to delete matching refs.')
const LINEAR = noParams('required_linear_history', 'Require linear history', 'Prevent merge commits from being pushed to matching refs.')
const MERGE_QUEUE: RuleSchema = {
  type: 'merge_queue',
  displayName: 'Require merge queue',
  description: 'Merges must be performed via a merge queue.',
  beta: false,
  parameterSchema: {
    name: 'merge_queue',
    fields: [
      {
        name: 'merge_method',
        display_name: 'Merge method',
        description: 'Method to use when merging changes from queued pull requests.',
        required: true,
        beta: false,
        type: 'string',
        allowed_options: [
          {display_name: 'Merge commit', value: 'MERGE'},
          {display_name: 'Squash and merge', value: 'SQUASH'},
          {display_name: 'Rebase and merge', value: 'REBASE'},
        ],
        default_value: 'MERGE',
        ui_control: 'merge_queue_merge_method',
      },
      int('max_entries_to_build', 'Build concurrency', 'Limit the number of queued pull requests requesting checks and workflow runs at the same time.', '0..100', 5, false),
      int('min_entries_to_merge', 'Minimum group size', 'The minimum number of PRs that will be merged together in a group.', '0..100', 1, false),
      int('max_entries_to_merge', 'Maximum group size', 'The maximum number of PRs that will be merged together in a group.', '0..100', 5, false),
      int(
        'min_entries_to_merge_wait_minutes',
        'Wait time to meet minimum group size (minutes)',
        'The time merge queue should wait after the first PR is added to the queue for the minimum group size to be met. After this time has elapsed, the minimum group size will be ignored and a smaller group will be merged.',
        '0..360',
        5,
        false,
      ),
      {
        name: 'grouping_strategy',
        display_name: 'Require all queue entries to pass required checks',
        description:
          'When this setting is disabled, only the commit at the head of the merge group, i.e. the commit containing changes from all of the PRs in the group, must pass its required checks to merge.',
        required: true,
        beta: false,
        type: 'string',
        allowed_options: [
          {display_name: 'ALLGREEN', value: 'ALLGREEN'},
          {display_name: 'HEADGREEN', value: 'HEADGREEN'},
        ],
        default_value: 'ALLGREEN',
        ui_control: 'merge_queue_grouping_strategy',
      },
      int(
        'check_response_timeout_minutes',
        'Status check timeout (minutes)',
        'Maximum time for a required status check to report a conclusion. After this much time has elapsed, checks that have not reported a conclusion will be assumed to have failed',
        '1..360',
        60,
        false,
      ),
    ],
  },
}
const DEPLOYMENTS: RuleSchema = {
  type: 'required_deployments',
  displayName: 'Require deployments to succeed',
  description: 'Choose which environments must be successfully deployed to before refs can be pushed into a ref that matches this rule.',
  beta: false,
  parameterSchema: {
    name: 'required_deployments',
    ui_options: {hide_settings_container: true},
    fields: [
      {
        name: 'required_deployment_environments',
        display_name: 'Deployment environments',
        description: 'The environments that must be successfully deployed to before branches can be merged.',
        required: true,
        beta: false,
        type: 'array',
        content_type: 'string',
        content_object: undefined,
        min_elements: null,
        max_elements: null,
        default_value: [],
        ui_control: 'required_deployments',
      },
    ],
  },
}
const SIGNATURES = noParams('required_signatures', 'Require signed commits', 'Commits pushed to matching refs must have verified signatures.')
const PULL_REQUEST: RuleSchema = {
  type: 'pull_request',
  displayName: 'Require a pull request before merging',
  description:
    'Require all commits be made to a non-target branch and submitted via a pull request before they can be merged.',
  beta: false,
  parameterSchema: {
    name: 'pull_request',
    fields: [
      int('required_approving_review_count', 'Required approvals', 'The number of approving reviews that are required before a pull request can be merged.', '0..10', 0),
      bool('dismiss_stale_reviews_on_push', 'Dismiss stale pull request approvals when new commits are pushed', 'New, reviewable commits pushed will dismiss previous pull request review approvals.'),
      bool('require_code_owner_review', 'Require review from Code Owners', 'Require an approving review in pull requests that modify files that have a designated code owner.'),
      bool('require_last_push_approval', 'Require approval of the most recent reviewable push', 'Whether the most recent reviewable push must be approved by someone other than the person who pushed it.'),
      bool('required_review_thread_resolution', 'Require conversation resolution before merging', 'All conversations on code must be resolved before a pull request can be merged.'),
      {
        name: 'allowed_merge_methods',
        display_name: 'Allowed merge methods',
        description:
          'When merging pull requests, you can allow any combination of merge commits, squashing, or rebasing. At least one option must be enabled.',
        required: false,
        beta: false,
        type: 'array',
        content_type: 'string',
        content_object: undefined,
        min_elements: 1,
        max_elements: null,
        default_value: ['merge', 'squash', 'rebase'],
        allowed_options: [
          {value: 'merge', display_name: 'Merge', description: 'Add all commits from the head branch to the base branch with a merge commit.'},
          {value: 'squash', display_name: 'Squash', description: 'Combine all commits from the head branch into a single commit in the base branch.'},
          {value: 'rebase', display_name: 'Rebase', description: 'Add all commits from the head branch onto the base branch individually.'},
        ],
      },
    ],
  },
}
const STATUS_CHECKS: RuleSchema = {
  type: 'required_status_checks',
  displayName: 'Require status checks to pass',
  description:
    'Choose which status checks must pass before the ref is updated. When enabled, commits must first be pushed to another ref where the checks pass.',
  beta: false,
  parameterSchema: {
    name: 'required_status_checks',
    fields: [
      bool(
        'strict_required_status_checks_policy',
        'Require branches to be up to date before merging',
        'Whether pull requests targeting a matching branch must be tested with the latest code. This setting will not take effect unless at least one status check is enabled.',
      ),
      {
        name: 'do_not_enforce_on_create',
        display_name: 'Do not require status checks on creation',
        description: 'Allow repositories and branches to be created if a check would otherwise prohibit it.',
        required: false,
        beta: false,
        type: 'boolean',
        default_value: false,
      },
      {
        name: 'required_status_checks',
        display_name: 'Required status checks',
        description: 'Status checks that are required.',
        required: true,
        beta: false,
        type: 'array',
        content_type: 'object',
        content_object: undefined,
        min_elements: 1,
        max_elements: null,
        default_value: [],
        ui_control: 'required_status_checks',
      },
    ],
  },
}
const FORCE_PUSH = noParams('non_fast_forward', 'Block force pushes', 'Prevent users with push access from force pushing to refs.')

const BRANCH_NAME = metadata('branch_name_pattern', 'Restrict branch names', 'Branch name')
const TAG_NAME = metadata('tag_name_pattern', 'Restrict tag names', 'Tag name')
const COMMIT_MESSAGE = metadata('commit_message_pattern', 'Restrict commit messages', 'Commit message')
const AUTHOR_EMAIL = metadata('commit_author_email_pattern', 'Restrict commit author emails', 'Author email')
const COMMITTER_EMAIL = metadata('committer_email_pattern', 'Restrict committer emails', 'Committer email')

/** Rule schemas for a ruleset target, as the legacy payload listed them. */
export function ruleSchemasFor(target: RulesetTarget): RuleSchema[] {
  if (target === 'tag') {
    return [CREATION, UPDATE, DELETION, LINEAR, DEPLOYMENTS, SIGNATURES, STATUS_CHECKS, FORCE_PUSH, COMMIT_MESSAGE, AUTHOR_EMAIL, COMMITTER_EMAIL, TAG_NAME]
  }
  return [
    CREATION,
    UPDATE,
    DELETION,
    LINEAR,
    MERGE_QUEUE,
    DEPLOYMENTS,
    SIGNATURES,
    PULL_REQUEST,
    STATUS_CHECKS,
    FORCE_PUSH,
    COMMIT_MESSAGE,
    AUTHOR_EMAIL,
    COMMITTER_EMAIL,
    BRANCH_NAME,
  ]
}
