# Notifications delivery

Scope: turning domain events into per-user notifications: subscriptions, recipient and reason computation, per-user channel routing (web inbox, email, mobile), the jobs that run it, and the inbox write. The REST notifications API is mentioned only for wiring. Email rendering/transport is in email.md.

## Summary

| Aspect | Legacy | Rust |
|---|---|---|
| Engine | Two paths: in-process **Newsies** (`lib/newsies`, 58 `.rb`) and the external **notifyd** service fed through hydro/Aqueduct (`packages/notifications/app/models/notifyd`, 50 top-level files) | `gitvault-notify` domain crate: subscriptions, mentions, reasons, recipients, handler routing, thread/inbox model |
| Package | `packages/notifications/` (235 `.rb`, 50 jobs) | `gitvault-store-mysql::notify` (legacy newsies tables), `gitvault-api-notify` (REST) |
| Trigger | `GitVault.newsies.trigger(object, ...)` (21 call sites), `Notifyd::NotifyPublisher#async_publish`, `SubscribeAndNotifyJob` from `NotificationsContent` | Outbox `IssueEvent` / `CommentCreated` decoded by `consumer::decode`; no domain writes those envelopes yet |
| Channels | web (inbox), email, mobile push (notifyd) | web (inbox upsert) implemented; email via `Outgoing` port (no adapter); no mobile |
| Runtime | Aqueduct jobs (`DeliverNotificationsJob`, `HydroNotifydDeliverWebJob`, ...) | `NotifyHandler` in `gitvault-worker`, **refused by config** until `Directory` and `Outgoing` adapters exist |

Coverage rating: **partial** (domain rules and MySQL storage are substantial; it is not reachable in production: no producers, no `Directory`/`Outgoing` adapters, consumer disabled, API not mounted).

## Legacy

### Newsies (in-process path)

- `lib/newsies/service.rb:65` `trigger(object, event_time:, recipient_ids:, reason:, is_update:)`: returns unless `GitVault.send_notifications?`, enqueues `Newsies::DeliverNotificationsJob` (optionally delayed for async spam checks). 21 call sites of `newsies.trigger` in `app`, `packages`, `lib`.
- `packages/notifications/app/jobs/newsies/deliver_notifications_job.rb`: loads the subject, computes subscribers and reasons, writes `notification_entries`/`notification_summaries`, calls handlers.
- `lib/newsies/handlers/email_handler.rb` and `web_handler.rb`; `lib/newsies/managers/web.rb`.
- `lib/newsies/delivery_options.rb` (handler per reason group), `settings.rb`, `settings_store.rb`, `active_record_settings_store.rb`, `reasons.rb`, `subscription.rb`, `thread_subscribe_options.rb`, `delivery_logger.rb`, `emails/` (26 message classes).
- `packages/notifications/app/models/newsies/` (16 files), `notifications/` (14 files, e.g. `settings.rb`).

### notifyd (dotcom path)

- `packages/notifications/app/models/notifyd/notify_publisher.rb`: `notifyd_enabled?` is `!GitVault.enterprise?`, so dotcom uses notifyd and enterprise uses Newsies. `async_publish` enqueues `Notifyd::PublishNotifyMessageJob` (delayed for spam checks), which sends a hydro message built by a subject adapter.
- Subject adapters (one per subject type): `issue_adapter.rb`, `issue_comment_adapter.rb`, `issue_event_adapter.rb`, `pull_request_adapter.rb`, `pull_request_review_adapter.rb`, `pull_request_review_comment_adapter.rb`, `commit_comment_adapter.rb`, `discussion_adapter.rb`, `discussion_comment_adapter.rb`, `release_adapter.rb`, `check_suite_adapter.rb`, `code_scanning_alert_adapter.rb`, `repository_advisory_adapter.rb`, `gate_request_adapter.rb`, `gist_comment_adapter.rb`, and others.
- `notifyd/email/` (18 files, renderers and from/no-reply addresses), `notifyd/mobile/` (27 files, push renderers), `notifyd/settings/` (17), `notifyd/operations/` (12), `notifyd/subscriptions/` (4), reply-to and unsubscribe tokens (`reply_to_token.rb`, `unsubscribe_token.rb`, `unsubscribe_from_link.rb`), `email_headers.rb`, `message_headers.rb`.
- Return path: `packages/notifications/app/jobs/hydro_notifyd_deliver_web_job.rb` (queue `hydro_notifyd_deliver_web_v1`, `:40`) writes the web inbox entry from notifyd's decision, mapping notifyd reasons to Newsies reasons with precedence (`ReasonsConverter`, `:45`).

### Other notification jobs (`packages/notifications/app/jobs/`, 50 files)

`subscribe_and_notify_job.rb` (subscribe @mentioned users/teams in batches of 10, then deliver; enqueued by `notifications_content.rb`), `subscribe_user_to_thread_job.rb`, `update_subscriptions_and_notify_job.rb`, `hydro_notifications_on_push_job.rb`, `deliver_repository_push_notification_job.rb`, `user_watch_repo_job.rb`, maintenance jobs (`purge_*`, `cleanup_*`, `notification_entries_limit_enforcer_job.rb`, `delete_expired_notifications_key_values_job.rb`), spam toggles, summaries/rollups (`update_notification_summary_with_locks_job.rb`, `recover_notification_summar*`), `newsies/` (15: `deliver_notifications_job.rb`, `mark_all_notifications_as_read_job.rb`, `delete_all_for_*`), `notifyd/` (2), `email_job.rb` / `email_reply_job.rb` / `email_unsubscribe_job.rb` (inbound replies).

## Rust

### Domain: `crates/domain/gitvault-notify` (about 3,100 lines)

- `lib.rs`: `ThreadType` (Issue, PullRequest, Discussion, Release, SecurityAlert, Commit, Gist, Other; `:40-77`), `ThreadRef` with legacy `thread_key` format (`:82-99`).
- `subscription.rs` (435): thread and repository subscriptions, thread-type watches, `subscribers`, `apply_subscribe`.
- `mention.rs` (484): mention parsing and `mention_diff` for edits.
- `reason.rs` (323): reasons and precedence.
- `recipients.rs` (361): explicit recipients, exclusions, `compute_recipients` (one reason per user).
- `delivery.rs` (292): `DeliverySettings` (watcher/participant/vulnerability/actions channels, custom email toggles, `own_email`; defaults email-on) and the per-reason `handlers` decision, from `lib/newsies/delivery_options.rb` and `settings.rb`.
- `thread.rs` (297): `NotificationEntry`, `apply_delivery` (converging upsert), list filters, mark read/done.
- `ports.rs`: `SubscriptionStore`, `EntryStore`, `SettingsStore`, `Directory` (users by login, teams, participants, `summary_for`), `ProcessedEvents`, `Outgoing` (`:139-146`).
- `consumer.rs` (408): `decode` maps `IssueEvent` and `CommentCreated` outbox payloads to `NotifyEvent` (ref updates return `None`); pipeline: subscribe mentionees, explicit recipients, subscribers, compute recipients, per-user handlers; `Handler::Web` writes the inbox entry (`:200`), `Handler::Email` calls `Outgoing::send` (`:213`).

### Storage: `crates/adapters/gitvault-store-mysql::notify`

- `store.rs`: `MysqlNotifyStore` over the legacy tables `notification_thread_subscriptions`, `notification_subscription_events`, `notification_subscriptions`, `notification_thread_type_subscriptions`, `notification_user_settings`, `notification_entries`, `notification_summaries`, plus rewrite-owned `notification_processed_events` (`lib.rs:1-25`). Only `list_type = 'Repository'` rows.
- `consumer.rs`: `MysqlNotifyConsumer` runs the domain consumer inside one transaction per database (effects + processed marker), at-least-once across two databases; the email hand-off sits outside the transaction, so a retry can resend email (`consumer.rs:20-23`).
- Missing-settings default differs from legacy and is documented (`lib.rs:21-25`).

### Runtime and API

- `crates/api/gitvault-worker/src/adapters.rs:186-208`: `NotifyHandler` adapts the consumer to the outbox runtime (storage errors retryable).
- `crates/api/gitvault-worker/src/main.rs:42-45`: handler instantiated with `MemDirectory`/`MemOutgoing` placeholders; `config.rs:178-181` refuses `GITVAULT_WORKER_CONSUMERS=notify` ("notify needs production Directory and Outgoing adapters, which are not built yet").
- `crates/api/gitvault-api-notify`: inbox, threads, thread/repository subscriptions, watchers (from `app/api/notifications.rb`, `repository_activity_subscriptions.rb`), in-memory backend; not used by `gitvault-server` (only `gitvault-worker` and `gitvault-api-review-comments` reference notify crates).

### Producers

`OutboxPayload::IssueEvent` and `CommentCreated` exist in `gitvault-core/src/outbox.rs:108-110`, but no domain service constructs them outside tests (grep for the variants finds only consumers: webhooks, notify, activity, audit, and core). So no event reaches the consumer today.

## What is needed

1. **Producers**: issues, timeline (comments), pulls and reviews must write `IssueEvent` / `CommentCreated` (and new kinds: review submitted, review requested, assignment, PR push, release published, check suite completed, security alert) to the outbox in their write transactions (fundamental 08).
2. **Production `Directory` adapter**: users by login (with suspension/spam filters), teams and members with read access to the thread, participants (author, assignees, commenters, reviewers), `summary_for` (exists inherently on `MysqlNotifyStore`; needs exposing through the port).
3. **Production `Outgoing` adapter** writing an email job (outbox kind or queue table) consumed by the mail sender (email.md). Make the hand-off transactional with the inbox write to avoid duplicate mail on retry.
4. **Enable the consumer** in `gitvault-worker` config once 2 and 3 exist; add `notify` to default consumers.
5. **Thread types beyond issues/PRs**: discussions, releases, commits (commit comments), gists, security alerts, CI (Actions/check suites, including the "failures only" setting), repository invitations; non-repository lists (legacy `list_type` other than `Repository`, e.g. teams/orgs) are not modelled.
6. **Watch-driven push notifications** (`hydro_notifications_on_push_job.rb`, `deliver_repository_push_notification_job.rb`) if in scope.
7. **Maintenance jobs**: entry limit enforcement, purges on repo archive/visibility change/user hidden, summary recovery, spam toggling.
8. **Mount `gitvault-api-notify`** in the server with the MySQL store (README lists notifications as in-memory only for the server).
9. Spam-check delay (legacy delays delivery so async spam checks finish) if a spam system exists.
10. Mobile push: likely out of scope unless a mobile client is targeted.

## Dependencies

- Outbox producers in issues/timeline/pulls (and their MySQL stores, which exist as `gitvault-store-mysql::issues` / `-pulls`).
- Email transport and templates (email.md).
- Authorization (`gitvault-authz`) for "can this user read the thread" in `Directory`.
- Users/orgs/teams persistent stores.
- Server MySQL wiring for the REST side.
