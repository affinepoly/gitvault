# 07. Authorization model

Status: Proposed
Source analyzed: `/work/decoded/app/platform/authorization/` (18 authorizer classes, including `user_to_server_authorizer.rb`, `user_with_scopes_authorizer.rb`, `user_programmatic_access_authorizer.rb`, `server_to_server_authorizer.rb`, `ip_allowlist.rb`, `saml.rb`), `lib/authorization/` (operations, results, content authorizer), about 415 `can_*?` methods, 25 classes defining `authorized?`, only 4 direct `.can?` calls, `db/abilities-structure.sql` (tables `abilities`, `roles`, `role_permissions`, `user_roles`, `fine_grained_permissions`, `apps_key_values`), and `lib/gh/dual_writer.rb` (`TRACK` and `BEST_EFFORT` write stages).

## What the current design does

- **Many authorizers, one per credential type.** Users, server-to-server apps, programmatic access tokens, scoped tokens, and granular actors each have their own authorizer. Each decides on its own rules.
- **Checks are spread across the code.** About 415 `can_*?` methods live on models and platform objects. Callers invoke them from controllers, views, mutations, and jobs. Only 4 call sites use a central `.can?`.
- **Permissions are stored as rows.** `abilities` links an actor to a subject with an action code, a priority, and a `parent_id`. Roles and `role_permissions` add a second model. `fine_grained_permissions` is a catalogue of actions with a `custom_roles_enabled` flag.
- **Restrictions layer on top.** IP allowlists, SAML organization constraints, and token scopes narrow what a credential can do. These are applied in the authorizers, not in one place.
- **Authorization data is dual-written.** Two schemas and tooling (`GH::DualWriter`, with best-effort stages) exist to move permission data between old and new stores.

## Problems

1. **No single answer to "may this principal do this?"** The same question can be answered by an authorizer, a model method, and a view helper, and the answers can disagree.
2. **Checks are easy to forget.** Nothing stops a new write path from skipping the check, because checks are not part of the write API.
3. **Per-row checks cause N+1 work.** Filtering a list calls `can_see?` for each item. The cost grows with the list.
4. **Scopes can widen access.** When a token's permissions and the user's permissions are combined by separate code paths, a bug in one path can grant more than either allows.
5. **Two representations of permission.** `abilities` rows and role tables are both sources of truth, and the dual-write tooling exists because of it.
6. **Best-effort writes.** A `BEST_EFFORT` stage can silently drop a permission change.

## Decision

1. **One pure decision function.** `authorize(principal, action, resource, context) -> Decision`. `Decision` is `Allow` or `Deny { reason }`. It has no side effects and no I/O beyond reading grants. It lives in the domain layer, not in controllers or models.
2. **Deny by default, and a missing answer is a deny.** A `Decision` that cannot be computed (for example, a missing grant table) is `Deny` with reason `Unavailable`. It is never `Allow`.
3. **Writes require proof.** Every command that changes state (fundamental 01's `UpdateRef` included) takes an `Authorized<C>` value, which only `authorize` can construct. The service layer cannot call the write path without it, so an unchecked write does not compile.
4. **Principals come from one authenticator.** Each credential type maps to a typed `Principal`. The authenticator is the only code that reads tokens, and it runs once per request. The rest of the code never inspects credential types.
5. **Credentials only narrow.** The effective permission is the intersection of the user's grants, the credential's scopes, and the request's network and SSO constraints. A credential can never add a permission the user does not have. This intersection is a single function with property tests.
6. **One permission catalogue.** Actions are a Rust `enum` generated from a single list (replacing `fine_grained_permissions` as the source of truth). Roles are named sets of actions. Grants reference an action and a subject.
7. **Grants are one table family, owned by the authorization domain.** Grants keep the `(actor, subject, action, parent)` shape, because the existing data already has it, so backfill is a copy. Role tables are folded into grants at write time. There is one representation.
8. **Lists filter in the query.** Readers do not call `can_see?` per row. The authorization domain produces a query predicate (for example, a repository visibility join) and the query applies it. Per-row checks are allowed only for single-resource reads.
9. **Not found hides private existence.** If a principal may not see a resource, the response is `NotFound`, not `Unauthorized`. This follows from `ErrorKind` mapping in fundamental 04.
10. **No dual writes.** Migration uses shadow evaluation: the Rust `authorize` runs alongside Ruby for the same request, and any disagreement is logged with both results. A domain cuts over only when disagreements reach zero for a fixed window. Backfill runs through the outbox (fundamental 03).
11. **Every decision is auditable.** Each `Decision` is recorded with principal id, action, subject, and reason, sampled for allows and fully recorded for denies.

## Consequences

- One answer to every permission question, and a compile-time guarantee that writes are checked.
- Adding a credential type means adding an authenticator, not touching every check.
- Cutover depends on shadow-evaluation data, which costs compute during migration.
- Forcing the catalogue into an enum means permission changes need a deploy. That is intended: permission model changes should be reviewed like code.
- Pure `authorize` makes the decision logic testable without a database.

## Open questions

1. Are the existing `abilities` priorities and `parent_id` semantics used for inheritance (for example, org to repo)? If so, the Rust grant resolution must reproduce them exactly. Needs a read of the Ruby resolution code before implementation.
2. How many actions exist today? `fine_grained_permissions` holds the list, but the count is not yet measured.
3. Should `NotFound` masking apply to organization and team resources too, or only repositories?

## Depends on

- 04. Error model (`Deny` maps to `NotFound` or `Unauthorized`).
- 06. API surface (credentials and scopes arrive through the API layer).
- 03. Storage engine (grant tables and backfill).

## Next fundamental

08. Background jobs and the outbox relay (delivery guarantees, retry policy, job identity, and how jobs are routed to services).
