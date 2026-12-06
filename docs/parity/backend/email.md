# Email (mailers, templates, delivery)

Scope: outbound transactional and notification email, templates, the SMTP transport, the delivery job, and inbound reply-by-email. Which notifications get emailed (routing rules) is in notifications-delivery.md.

## Summary

| Aspect | Legacy | Rust |
|---|---|---|
| Mailer classes | 81 top-level `app/mailers/*.rb` (86 `.rb` incl. subfolders) + `Notifyd::BridgeMailer` | None |
| Mailer methods (`def` at class level) | 650 across `app/mailers` | None |
| Templates | 955 `.erb` + 4 `.css` under `app/views/mailers/` (85 subfolders) | None |
| Notification email messages | 26 files in `lib/newsies/emails/` rendered by `NewsiesMailer` | `Outgoing` port only (`gitvault-notify/src/ports.rs:139-146`), in-memory impl |
| Transport | ActionMailer SMTP (`config/environments/production.rb:22`, `config/initializers/action_mailer.rb`) | None |
| Delivery job | `ApplicationDeliveryJob` on queue `mailers`; critical-mail queues | None |
| Inbound replies | Twirp `MailReplies` handler → `EmailReplyJob` / `EmailUnsubscribeJob` | None |
| Email address rules | `UserEmail` model | `gitvault-users/src/email.rs` (validation, primary/verified/bouncing, `notifiable`) |

Coverage rating: **none** for sending (only the notification hand-off port and address-model rules exist).

Out of scope here: 18 Copilot/Codespaces/Spark mailers (`ls app/mailers | grep -iE '^copilot|codespaces|spark'` = 18 files).

## Legacy

### Mailers

- `app/mailers/` holds 81 mailer files at top level plus `actions/larger_runners_non_usage_mailer.rb`, `billing/billing_platform_usage_report_mailer.rb`, `api_versioning/`, and `application_mailer/set_custom_headers.rb`. No package contains an `app/mailers` directory; the only mailer outside `app/mailers` is `packages/notifications/app/models/notifyd/bridge_mailer.rb`.
- About 650 mailer action methods (count of `^  def [a-z]` lines, includes some private helpers, so the true action count is somewhat lower).
- Most-used mailers by `.deliver_later`/`.deliver_now` call sites (631 call sites in `app`, `packages`, `lib`): `AccountMailer` 65, `BusinessMailer` 55, `BillingNotificationsMailer` 25, `OrganizationMailer` 23, `RepositoryMailer` 17, `SecretScanningMailer` 16, `SponsorsPrimerMailer` 11, `TradeScreeningMailer` 8, `StaffAccessMailer` 7, `PagesMailer` 7, `MarketplaceMailer` 6, `SuccessionMailer` 5, `RevokedCredentialMailer` 5, `IntegrationMailer` 5, `CriticalAccountLoginMailer` 5.
- Domains covered (by file name): account and security (`account_mailer`, `account_recovery_mailer`, `critical_account_login_mailer`, `critical_account_recovery_mailer`, `security_mailer`, `revoked_credential_mailer`, `staff_access_mailer`, `ip_allowlist_mailer`), orgs/enterprise (`organization_mailer`, `business_*` (7), `enterprise_mailer`, `enterprise_managed_user_mailer`, `*_limits_mailer` (4), `succession_mailer`), repositories (`repository_mailer`, `repository_push_notification_mailer`, `pages_mailer`, `source_import_mailer`, `migrations_mailer`, `porter_mailer`), webhooks/apps (`hook_mailer`, `integration_mailer`, `marketplace_mailer`), security products (`secret_scanning_mailer`, `advanced_security_mailer`, `code_scanning_*`, `security_center_mailer`), billing (`billing_*`, `metered_transition_mailer`, `sponsors_*`), notifications (`newsies_mailer`, `reminders_mailer`, `email_subscriptions_mailer`), marketing/programs (`signups_*`, `startup_program_mailer`, `research_participants_mailer`, `developer_program_membership_mailer`, etc.).

### Base class and policy: `app/mailers/application_mailer.rb`

- `self.delivery_job = ApplicationDeliveryJob`; default `from` noreply, `return_path` noreply, `X-Auto-Response-Suppress: All`; `append_view_path app/views/mailers`; URL host from `GitVault.host_name_with_tenant`, scheme from `GitVault.ssl`.
- `before_action :ensure_smtp_enabled` aborts when SMTP is configured but `GitVault.smtp_enabled?` is false (`application_mailer.rb:592-594`).
- Proxima (multi-tenant) guard: mail must be sent from a tenant-scoped sender; `UnscopedProximaSenderError` blocks unscoped mail; `resolve_tenant` hook per mailer.

### Transport

- `config/environments/production.rb:22`: `delivery_method = :smtp`.
- `config/initializers/action_mailer.rb`: SMTP settings from `GitVault.smtp_domain/address/port/user_name/password/authentication/enable_starttls_auto`; user/password dropped when authentication is blank.

### Delivery jobs

- `app/jobs/application_delivery_job.rb`: queue `mailers`; `retry_on` SMTP/timeout/socket errors with polynomial backoff; a short allow list of SMTP errors discarded silently (unknown recipient, message too big, bad syntax); fatal/auth errors reported to failbot; metrics per mailer.
- Critical mail: `app/jobs/account_login/critical_mailers_delivery_job.rb`, `app/jobs/helphub/critical_mailers_delivery_job.rb`; queues `critical_mailers`, `account_login_critical_mailers`, `helphub_critical_mailers` (`config/background_job_queues/account_login.yml:226-258`).
- Other email-sending jobs in `app/jobs/`: `deliver_combined_vulnerability_alert_emails_job.rb`, `trigger_combined_vulnerability_alert_emails_job.rb`, `marketplace_subscription_cancel_email_job.rb`, `startup_program_coupon_email_job.rb`, `business_organization_invitation_review_digest_job.rb`, `packages/notifications/app/jobs/deliver_repository_push_notification_job.rb`. Mailchimp jobs (`mailchimp_*`, 7) are marketing list sync, not mail sending.

### Notification email

- `lib/newsies/handlers/email_handler.rb`: resolves a `Newsies::Emails::*` message (`MessageResolver`), filters undeliverable / org-restricted, renders `NewsiesMailer.notification(message)` (`:75`) and calls `deliver_now` synchronously (`:145`).
- `lib/newsies/emails/` (26 files): message classes per subject (`issue`, `issue_comment`, `pull_request`, `pull_request_review`, `pull_request_review_comment`, `pull_request_push_notification`, `commit_comment`, `release`, `discussion*`, `check_suite_event_notification`, `repository_advisory*`, `security_advisory_notification`, `vulnerable_repository_notification`, `repository_invitation`, `gist_comment`, `gate_request`, ...), building headers (`Message-ID`, `In-Reply-To`, `List-ID`, `X-GitVault-Reason` style headers, likely), reply-to with a signed reply token.
- `app/views/mailers/newsies/` (18 templates).
- `Notifyd::BridgeMailer` + `bridge_mail_renderer.rb`: renders Newsies email bodies for the external notifyd service (body only, no tracking pixel).

### Inbound email

- `app/api/internal/twirp/mail_replies/replies/v1/replies_api_handler.rb`: the external mail-replies service submits parsed replies (`EmailReplyJob.perform_later`) and unsubscribes.
- `packages/notifications/app/jobs/email_job.rb` (queue `email`), `email_reply_job.rb`, `email_unsubscribe_job.rb`: resolve the reply token (`lib/github/email/token.rb`) and create comments or unsubscribe.

## Rust

- No SMTP or mail crate in the workspace: grep for `smtp|lettre|mailer|send_email|EmailSender` over `crates/**/*.rs` and `Cargo.toml` finds only address-validation code and the notification port.
- `crates/domain/gitvault-notify/src/ports.rs:139-146`: `Outgoing::send(handler, user, summary, reason)`, "Hand-off to the email sender (a separate job)". Only implementations: `MemOutgoing` (`memory.rs:255`) and test fakes.
- `crates/domain/gitvault-notify/src/consumer.rs:213`: `Handler::Email` routes to `outgoing.send`.
- `crates/domain/gitvault-notify/src/delivery.rs`: email/web channel settings (`DeliverySettings`, defaults email-on), the per-reason handler decision from `lib/newsies/delivery_options.rb`.
- `crates/api/gitvault-worker/src/config.rs:178-181`: the `notify` consumer is refused until production `Directory` and `Outgoing` adapters exist.
- `crates/domain/gitvault-users/src/email.rs`: `UserEmail` (verified, primary, backup, stealth, bouncing, suppressed at `:58-92`), `validate_new_email` (`:359`), `normalize` (`:400`), `notifiable` (`:501`): which addresses may receive mail. No verification-mail or password-reset mail flow.

## What is needed

1. **Mail transport crate** (e.g. `gitvault-mail` adapter): SMTP client with STARTTLS/implicit TLS, auth modes matching `GitVault.smtp_*`, connection reuse, timeouts; a no-op/file sink for development and tests. Settings in server/worker config (see configuration.md); SMTP password as a secret.
2. **Message model and rendering**: MIME multipart (text + HTML), headers (`From`, `Reply-To`, `Return-Path`, `Message-ID`, `In-Reply-To`/`References`, `List-ID`, `List-Unsubscribe`, `X-Auto-Response-Suppress`), a template engine (askama/minijinja) and a port of the templates actually needed. 955 ERB files will not be ported wholesale; pick a prioritized subset.
3. **Delivery job**: an email outbox kind (or a dedicated queue table) consumed by the worker; retry on transient SMTP errors, dead-letter on permanent ones (fundamental 08: no silent discards, unlike `DISCARD_EXCEPTIONS`); a priority lane for critical mail (login/recovery).
4. **Production `Outgoing` adapter** for notifications: render `Newsies::Emails::*`-equivalent messages for issues, comments, pull requests, reviews, pushes, releases (the 26 legacy message types, in-scope subset), with reply tokens.
5. **Priority transactional mails** (likely first needed): email verification, password reset / account recovery, new-device/critical login, 2FA changes, credential revocation, org/repo invitations, repository transfer, hook disable notices, security alerts.
6. **Inbound replies** (optional, later): reply token sign/verify (`lib/github/email/token.rb`), an ingestion endpoint, and comment-creation from replies; unsubscribe handling.
7. **Bounce/suppression** handling feeding `UserEmail::is_bouncing/is_suppressed`.
8. Multi-tenant sender scoping only if a Proxima-like deployment is in scope (likely not).

## Dependencies

- Notifications pipeline (notifications-delivery.md): `Directory` adapter, outbox producers for issue/comment events.
- Persistent users/emails store (README: no MySQL users adapter yet) to resolve recipient addresses.
- Configuration and secrets (SMTP credentials, reply-token signing key).
- Background job runtime (`gitvault-jobs`) for the delivery queue.
- Account flows (signup, verification, password reset) exist only partially in Rust; mails for them depend on those flows being built.
