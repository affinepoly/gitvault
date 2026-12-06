/**
 * Webhook events and form logic, from the legacy hooks UI:
 * - Event list: `Hook::EventRegistry.subscribable_by` for a repository target
 *   (packages/STAR/app/models/hook/event/STAR_event.rb in /work/decoded): event type, display name
 *   (`display_name` or `event_type.gsub("_", " ").pluralize`, humanized) and description,
 *   sorted by display name (`Hooks::ShowView#hook_events`). Events behind feature flags
 *   (`feature_flag_ui_note?`), integration-only and organization-only events are left out.
 * - Event choice radios (`push` / `all` / `custom`) and `events_sentence`
 *   (app/view_models/hooks/show_view.rb).
 * - Status class and message (`Hooks::ShowView#status_class`, `#status_message`).
 */
import type { Hook, HookStatusLabel } from '../../../api/settings/hooks';

export interface HookEvent {
  type: string;
  name: string;
  description: string;
}

const sentence = (subject: string, actions: string[]) =>
  `${subject} ${actions.length > 1 ? `${actions.slice(0, -1).join(', ')}, or ${actions[actions.length - 1]}` : actions[0]}.`;

/** `[event_type, display_name override | null, description]`. */
const RAW: [string, string | null, string][] = [
  ['branch_protection_configuration', null, 'All branch protections disabled or enabled for a repository.'],
  ['branch_protection_rule', null, 'Branch protection rule created, deleted or edited.'],
  ['check_run', null, 'Check run is created, requested, rerequested, or completed.'],
  ['check_suite', null, 'Check suite is requested, rerequested, or completed.'],
  ['code_scanning_alert', null, 'Code Scanning alert updated. This event is triggered when the assignees or state of the alert changes. The state can be created, fixed in branch, or closed.'],
  ['commit_comment', null, 'Commit or diff commented on.'],
  ['create', 'branch or tag creation', 'Branch or tag created.'],
  ['custom_property_values', null, 'Custom property values are changed for a repository'],
  ['delete', 'branch or tag deletion', 'Branch or tag deleted.'],
  ['dependabot_alert', null, 'Dependabot alert auto_dismissed, auto_reopened, created, dismissed, reopened, fixed, or reintroduced.'],
  ['deploy_key', null, 'A deploy key is created or deleted from a repository.'],
  ['deployment', null, 'Repository was deployed or a deployment was deleted.'],
  ['deployment_status', null, 'Deployment status updated from the API.'],
  ['discussion', null, sentence('Discussion', ['created', 'edited', 'closed', 'reopened', 'pinned', 'unpinned', 'locked', 'unlocked', 'transferred', 'answered', 'unanswered', 'labeled', 'unlabeled', 'had its category changed', 'was deleted'])],
  ['discussion_comment', null, 'Discussion comment created, edited, or deleted.'],
  ['dismissal_request_code_scanning', 'dismissal requests for code scanning alerts', 'Code scanning alert dismissal request created, cancelled, approved, or denied.'],
  ['dismissal_request_dependabot', 'dismissal requests for Dependabot alerts', 'Dependabot alert dismissal request created, cancelled, approved, or denied.'],
  ['dismissal_request_secret_scanning', 'dismissal requests for secret scanning alerts', 'Secret scanning alert dismissal request created, cancelled, approved, or denied.'],
  ['exemption_request_push_ruleset', 'bypass requests for push rulesets', 'Push ruleset bypass request created, cancelled, completed, approved, or denied.'],
  ['exemption_request_secret_scanning', 'bypass requests for secret scanning push protections', 'Secret scanning push protection bypass request created, cancelled, completed, approved, or denied.'],
  ['fork', null, 'Repository forked.'],
  ['gollum', 'wiki', 'Wiki page updated.'],
  ['issue_comment', null, 'Issue comment created, edited, or deleted.'],
  ['issue_dependencies', null, 'Issue dependencies - such as blocked by or blocking - added or removed.'],
  ['issues', null, sentence('Issue', ['opened', 'edited', 'deleted', 'transferred', 'pinned', 'unpinned', 'closed', 'reopened', 'assigned', 'unassigned', 'labeled', 'unlabeled', 'milestoned', 'demilestoned', 'locked', 'unlocked', 'typed', 'untyped', 'field added', 'field removed'])],
  ['label', null, 'Label created, edited or deleted.'],
  ['member', 'collaborator add, remove, or changed', 'Collaborator added to, removed from, or has changed permissions for a repository.'],
  ['merge_group', null, 'Merge Group requested checks, or was destroyed.'],
  ['meta', null, 'This particular hook is deleted.'],
  ['milestone', null, 'Milestone created, closed, opened, edited, or deleted.'],
  ['package', null, 'GitVault Packages published or updated in a repository.'],
  ['page_build', null, 'Pages site built.'],
  ['project', null, 'Project created, updated, or deleted.'],
  ['project_card', null, 'Project card created, updated, or deleted.'],
  ['project_column', null, 'Project column created, updated, moved or deleted.'],
  ['public', 'visibility changes', 'Repository changes from private to public.'],
  ['pull_request', null, sentence('Pull request', ['assigned', 'auto merge disabled', 'auto merge enabled', 'closed', 'converted to draft', 'demilestoned', 'dequeued', 'edited', 'enqueued', 'labeled', 'locked', 'milestoned', 'opened', 'ready for review', 'reopened', 'review request removed', 'review requested', 'stacked', 'synchronized', 'unassigned', 'unlabeled', 'unlocked'])],
  ['pull_request_review', null, 'Pull request review submitted, edited, or dismissed.'],
  ['pull_request_review_comment', null, 'Pull request diff comment created, edited, or deleted.'],
  ['pull_request_review_thread', null, 'A pull request review thread was resolved or unresolved.'],
  ['push', null, 'Git push to a repository.'],
  ['registry_package', null, 'Registry package published or updated in a repository.'],
  ['release', null, sentence('Release', ['created', 'edited', 'published', 'unpublished', 'deleted'])],
  ['repository', null, sentence('Repository', ['created', 'deleted', 'archived', 'unarchived', 'publicized', 'privatized', 'edited', 'renamed', 'transferred'])],
  ['repository_advisory', null, 'Repository advisory published or reported.'],
  ['repository_ruleset', null, 'Repository ruleset created, deleted or edited.'],
  ['repository_vulnerability_alert', null, 'Dependabot alert (aka dependency vulnerability alert) created, resolved, or dismissed on a repository.'],
  ['secret_scanning_alert', null, 'Secrets scanning alert created, resolved, reopened, validated, or publicly leaked.'],
  ['secret_scanning_alert_location', null, 'Secrets scanning alert location created.'],
  ['secret_scanning_scan', null, 'Secrets scanning scan completed.'],
  ['security_and_analysis', null, 'Code security features enabled or disabled for a repository.'],
  ['status', null, 'Commit status updated from the API.'],
  ['sub_issues', null, 'Sub-issues added or removed, and parent issues added or removed.'],
  ['team_add', null, 'Team added or modified on a repository.'],
  ['watch', null, 'User stars a repository.'],
  ['workflow_job', null, 'Workflow job queued, waiting, in progress, or completed on a repository.'],
  ['workflow_run', null, 'Workflow run requested or completed on a repository.'],
];

/** ActiveSupport `pluralize` for the last word of an event name (the cases the registry hits). */
export function pluralize(s: string): string {
  if (/sis$/.test(s)) return `${s.slice(0, -2)}es`;
  if (/(ss|us|x|ch|sh)$/.test(s)) return `${s}es`;
  if (/s$/.test(s)) return s;
  if (/[^aeiou]y$/.test(s)) return `${s.slice(0, -1)}ies`;
  return `${s}s`;
}

/** ActiveSupport `humanize`: first letter upper case, rest unchanged. */
const humanize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

export const HOOK_EVENTS: HookEvent[] = RAW.map(([type, display, description]) => ({
  type,
  name: humanize(display ?? pluralize(type.replace(/_/g, ' '))),
  description,
})).sort((a, b) => a.name.localeCompare(b.name));

export const WILDCARD = '*';

export type EventChoice = 'push' | 'all' | 'custom';

/** `push_event_only` / `wildcard_event` / `custom_events`. */
export function eventChoice(events: string[]): EventChoice {
  if (events.length === 1 && events[0] === 'push') return 'push';
  if (events.includes(WILDCARD)) return 'all';
  return 'custom';
}

/** Events sent to the API for a radio choice and the individual checkboxes. */
export function eventsFor(choice: EventChoice, selected: string[]): string[] {
  if (choice === 'push') return ['push'];
  if (choice === 'all') return [WILDCARD];
  return selected.filter((e) => e !== WILDCARD);
}

/** `Array#to_sentence`. */
export function toSentence(words: string[]): string {
  if (words.length <= 1) return words[0] ?? '';
  if (words.length === 2) return `${words[0]} and ${words[1]}`;
  return `${words.slice(0, -1).join(', ')}, and ${words[words.length - 1]}`;
}

/** `events_sentence`: "all events" for the wildcard, else the event types as a sentence. */
export const eventsSentence = (events: string[]) => (events.includes(WILDCARD) ? 'all events' : toSentence(events));

export type HookStatusClass = 'success' | 'failure' | 'pending' | 'inactive';

/** `Hookshot::Delivery.status_code_to_class` via the label, with inactive hooks first. */
export function hookStatusClass(h: Pick<Hook, 'active' | 'last_response'>): HookStatusClass {
  if (!h.active) return 'inactive';
  const label = h.last_response?.status ?? 'unused';
  if (label === 'active') return 'success';
  if (label === 'unused') return 'pending';
  return 'failure';
}

const ERROR_MESSAGE = 'Last delivery was not successful.';

/** `Hooks::ShowView#status_message`. */
export function hookStatusMessage(h: Pick<Hook, 'active' | 'last_response'>): string {
  if (!h.active) return 'This hook is inactive.';
  const label: HookStatusLabel = h.last_response?.status ?? 'unused';
  if (label === 'active') return 'Last delivery was successful.';
  if (label === 'unused') return 'This hook has never been triggered.';
  if (label === 'hookshot_error') return `${ERROR_MESSAGE} An exception occurred.`;
  return `${ERROR_MESSAGE} ${h.last_response?.message ?? ''}.`;
}

/** `Hooks::ShowView#base_url`: scheme, host, port and path, without query or credentials. */
export function hookBaseUrl(url: string | undefined): string {
  if (!url) return 'Could not parse URL';
  const withScheme = /^https?:\/\//i.test(url) ? url : `http://${url}`;
  try {
    const u = new URL(withScheme);
    return `${u.protocol}//${u.hostname}${u.port ? `:${u.port}` : ''}${u.pathname}`;
  } catch {
    return 'Could not parse URL';
  }
}

export interface HookFormErrors {
  url?: string;
  events?: string;
}

/** Client-side checks before submitting (the API validates `url` as a URI). */
export function validateHookForm(url: string, choice: EventChoice, selected: string[]): HookFormErrors {
  const errors: HookFormErrors = {};
  const trimmed = url.trim();
  if (!trimmed) errors.url = "Payload URL can't be blank";
  else {
    try {
      const u = new URL(trimmed);
      if (u.protocol !== 'http:' && u.protocol !== 'https:') errors.url = 'Payload URL must be an http(s) URL';
    } catch {
      errors.url = 'Payload URL is not a valid URL';
    }
  }
  if (choice === 'custom' && eventsFor(choice, selected).length === 0) errors.events = 'Select at least one event';
  return errors;
}
