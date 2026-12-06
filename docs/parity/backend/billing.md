# Billing (non-REST backend)

Scope: plans, entitlements and seats, metered usage, budgets, payment processors, subscriptions, dunning, invoicing, and the jobs and stream processors behind them. REST endpoints are mentioned only where they are the visible edge of this machinery. Copilot and Codespaces billing are out of scope.

## 1. Legacy

### 1.1 `packages/billing` (550 files)

| Area | Location | Count / notes |
|---|---|---|
| Models | `packages/billing/app/models/**` | 367 `.rb` files; 108 directly in `models/billing/` |
| Plans | `packages/billing/app/models/github/plan.rb` (`GitVault::Plan`), data in `config/plans.yml` and `config/enterprise-plans.yml` | Four plans defined in YAML (free, enterprise, emu_user, business_plus, per the Rust port's reading, crates/domain/gitvault-billing/src/plan.rs:4-8) |
| Plan subscriptions | `models/billing/plan_subscription*` (16), `plan_change*`, `pending_plan_change.rb`, `schedule_plan_change.rb`, `plan_trial.rb`, `proration_math.rb` | upgrades/downgrades, scheduled changes, proration |
| Payment processors | `models/billing/payment_processors*`, `zuora/` (36 + `zuora/webhooks` 13), `stripe/` (9 + `stripe/webhooks` 11), `paypal/` (3), `azure/` (11), `apple/`, `google_play/` (in-app purchases), `braintree_transaction.rb` | external processors; Zuora is the invoicing system of record |
| Transactions / receipts | `billing_transaction*.rb`, `receipt*.rb`, `refund.rb`, `dispute*.rb` | |
| Dunning | `dun_subscription.rb`, `manual_dunning_period.rb`, `reset_billing_status.rb`, notifications (`models/billing/notifications`, 15) | billing trouble, locked accounts |
| Metered billing | `metered_product.rb`, `metered_billable.rb`, `metered_usage/` (`billable_quantity_calculator_result.rb`, `usage_report_request.rb`), `metered_billing/hourly_rate_calculator.rb`, `metered_usage_export.rb`, `prepaid_metered_usage_refill*.rb`; products in `config/metered_products.yml` (Product / SKU / rate plan) | |
| Billing Platform client | `models/billing/platform/api/` (14): `client.rb` wraps the `billing-platform/client` gem (`BILLING_PLATFORM_SERVICE_NAME = "billing-platform"`); budgets, cost centers, usage line items, pricing, pooled entitlements, admin triggers (invoice generation, Azure emission, watermark workflow, dead-letter processing) | usage and budgets are owned by an external service |
| Cache / KV | `models/billing/cache/` (6), `models/billing/kv.rb` | |
| Public interface | `app/public/billing/**` (~40) | package boundary used by other packages |
| Jobs | `packages/billing/app/jobs/**` | 113 `.rb` files (44 top-level, 55 in `jobs/billing/`, plus `zuora/`, `billing/zuora/`, `auth_and_capture/`, `migration/`, `trade_controls/sdn`, `abuse/`) |
| Stream processors | `app/stream_processors/github/stream_processors/billing/`: `zuora_webhook_processor.rb`, `zuora_webhook_verification_processor.rb`, `azure_subscription_state_processor.rb` | consume Kafka/Hydro topics |

Related packages: `trade_compliance` (sanctions restrictions), `licensing` (seat rules), `marketplace`, `github_sponsors`, `credit_decision_engine`.

### 1.2 Job groups (from `ls packages/billing/app/jobs`)

- Billing run and cycle: `billing_run_start_job`, `billing_job`, `create_product_for_billing_cycle_job`, `synchronize_plan_subscription_job`, `perform_pending_plan_changes_job`, `run_pending_plan_change_job`, `resume_/suspend_plan_subscription_job`.
- Payments: `collect_payment_for_upgrade_job`, `retry_failed_payment_job`, `verify_payment_method_job`, `payment_method_removal_job`, `create_/cancel_authorization_billing_transaction_job`, `reverse_transaction_job`, `auth_and_capture/check_billable_entities_metered_usage_for_authorization_thresholds_job`.
- Processor webhooks: `stripe_webhook_job`, `paypal_webhook_job`, `zuora_webhook_job`, `zuora/webhooks_fanout_job`, `retrieve_failed_zuora_webhooks_job`, `verify_zuora_webhook_publishes_job`, `check_unprocessed_webhooks_job`.
- Zuora sync: `create_zuora_product_job`, `update_zuora_account_information_job`, `sync_zuora_tax_exempt_status_job`, `collect_zuora_invoice_job`, `billing/zuora/{reconcile_invoices,negative_invoice,sync_metered_product_uuids_from_zuora}_job`.
- Dunning / checks (mostly scheduled): `*_billing_trouble_check_job`, `*_manual_dunning_check_job`, `daily_customer_without_payment_information_dunning_check_job`, `disabled_org_*_check_job`, `debt_hunter_*_batched_job`, `upcoming_ghe_renewal_check_job`, `enterprise_cloud_trial_check_job`, `expired_education_coupon_check_job`.
- Email: `email_invoice_job`, `email_invoices_for_transaction_job`, `billing_expiring_card_reminder(s)_job`, `billing_free_trial_reminder_job`, `billing_coupon_reminder_job`, `billing/send_email_to_eloqua_job`.
- In-app purchases: `synchronize_apple_iap_*`, `synchronize_google_iap_*`, `process_mobile_store_notification_job`.
- Billing Platform: `onboard_/offboard_customer_*_billing_platform_job`, `update_customer_in_billing_platform_job`, `migration/*`, `dead_letter_queue_clear_job`.
- Misc: `billing_update_exchange_rates_job`, `sync_vat_code_job`, `billing_kv_cleanup_job`, `hydro_salesforce_*`.

Queue config: `config/background_job_queues/advanced_security_billing.yml` and others (queue definitions, see jobs.md).

## 2. Rust

### 2.1 `crates/domain/gitvault-billing` (~1.0k lines non-test)

Crate doc (src/lib.rs:1-4): "Domain only: no payment, tax or screening flows."

- `plan.rs`: `Plan`, `Feature`, `Limit`, `Visibility`; plan table ported from `config/plans.yml`; `Plan::find` returns none for plan names that legacy names but never defines (plan.rs:1-8).
- `entitlements.rs`: `Entitlements` port (entitlements.rs:101), `plan_allows`, `plan_limit`, `Decision`/`DenyReason`, `UpgradeGate`.
- `seats.rs`: seat counting (`org_seat_holders` :24, `org_filled_seats` :44, `repo_at_seat_limit` :63, `OrgSeats::has_seat_for` :90), from `packages/licensing`.
- `trade.rs`: trade-compliance restrictions as data (read-only effects).
- `memory.rs`: `MemEntitlements`, `UnlimitedEntitlements`.

Grep shows no crate outside the billing crates uses `Entitlements` or `plan_allows`, so plan limits (private repo/collaborator caps, feature gates) are not enforced anywhere in the Rust write paths yet.

### 2.2 `crates/domain/gitvault-billing-usage` (~1.6k lines non-test)

- `products.rs`: metered products/SKUs/rate plans from `config/metered_products.yml`.
- `quota.rs`: included quantities and billable quantity.
- `period.rs`: usage report periods.
- `report.rs`: `UsageStore` port with `record` and `query` (report.rs:97-102), per-product summaries.
- `budget.rs`: budgets, validation with legacy messages, `BudgetStore` port (budget.rs:195), spending enforcement decision.
- `ports.rs`: `PaymentProcessor` (charge/refund, :30) and `InvoiceProvider` (:47) as ports only; the single adapter `NoPayments` refuses everything with `Unavailable` (:51-66).
- `memory.rs`: `MemBudgets`, `MemUsage`.

### 2.3 `crates/api/gitvault-api-billing`

Routes (src/lib.rs:139-157): retired per-product endpoints returning 410, `/settings/billing/usage` for user/org/enterprise, org budgets CRUD. Not a dependency of `gitvault-server` (crates/api/gitvault-server/Cargo.toml), so not served.

### 2.4 Absent

- No MySQL (or Billing Platform) adapter for `UsageStore`, `BudgetStore`, `Entitlements`; no `gitvault-store-mysql-billing` crate exists in `crates/adapters`.
- No payment processor, Zuora, Stripe, PayPal, Azure, IAP integration; no processor webhook intake.
- No billing jobs (billing run, dunning, sync, reminders) and no stream processors.
- No subscription/plan-change model (plan subscriptions, pending changes, proration, trials, coupons).
- No billing email.
- Cost centers, usage report exports, credits endpoints (app/api/billing.rb:367-850, app/api/billing_usage_report_exports.rb) not ported.

## 3. What is needed

1. Decide the system of record during coexistence. Legacy delegates usage, budgets and cost centers to the external Billing Platform and invoicing to Zuora; the simplest compatible path (likely) is a Rust client for the same Billing Platform API implementing `UsageStore` and `BudgetStore`, leaving payment flows in legacy.
2. A plan/subscription read adapter (MySQL `plan_subscriptions`, user/org `plan` columns) implementing `Entitlements`, then call it from the write paths that legacy gates (private repository creation, collaborator invites, org seats, Actions/Packages limits).
3. Usage metering emission: Actions minutes, Packages/shared storage, Advanced Security committers must be reported (legacy pushes to the metered billing system); needs outbox events from `gitvault-actions` etc.
4. If payment flows are ported at all: processor adapters behind `PaymentProcessor`/`InvoiceProvider`, signed webhook intake for Stripe/Zuora/PayPal with verification (legacy `zuora_webhook_verification_processor.rb`), idempotent processing, dead-letter handling.
5. Scheduled jobs: billing run, dunning checks, renewal/trial checks, reminders (needs a scheduler; gitvault-jobs has no cron, see jobs.md).
6. Billing emails (invoices, failed payment, expiring card, trial reminders) via the email pipeline (email.md).
7. Mount `gitvault-api-billing` in the server with real adapters; port cost centers, credits and usage report exports.
8. Trade-compliance enforcement wiring (`trade.rs` restrictions applied in repo/org write paths).

## 4. Dependencies

- jobs.md (scheduler, queue for long-running billing jobs), email.md, configuration.md (Billing Platform / processor endpoints and credentials via secret store), webhook-delivery.md (TLS HTTP client; billing APIs are HTTPS), audit-log.md (billing changes are audited), enterprise-admin.md (stafftools billing screens).
- Account/org persistent stores (`gitvault-store-mysql::accounts`) for seat counting inputs.
