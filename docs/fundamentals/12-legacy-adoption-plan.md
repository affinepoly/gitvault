# 12. Legacy adoption plan

Status: Proposed
Source analyzed: `/work/work/metadata.json` (pinned `git_sha` `78112ff9ea5446fa6f326431d8ac023ac7baefc4`, `inputs_ref` `777d6c4f0eb50cab0bb0aea74a91a06d89cb37c1`), `/work/decoded/` (the Rails monolith, not a git checkout in this snapshot), `/work/work/README.md`, and the findings from fundamentals 01 to 11. The test suite is not in the snapshot (see fundamental 10 and its addendum).

## Starting point

- The legacy code is a Rails monolith of about 3.8 GB. About 2.2 GB of it is `vendor/`, and about 540,000 files in total.
- The snapshot is not a git checkout. The pin is the `git_sha` in `metadata.json`. Every adoption step records which commit it came from.
- The test suite, which is the executable description of current behavior, is absent from the snapshot. It must be obtained before anything else is validated.
- The repo mixes three kinds of content: source (`app/`, `lib/`, `config/`, `db/`), generated output (`config/kustomize/overlays/*` rendered manifests, `db/vschema/*.json`, `config/schema.*.graphql`), and material that must not be adopted (`vendor/`, `tmp/`, `log/`, `data/`, and secret values).

## Principles

1. **Adopt, don't copy.** Legacy code is brought in at a pinned commit, with its history or a recorded hash. Nothing is copied by hand without a record.
2. **Keep the legacy running until replaced.** Ruby services stay in production throughout. Adoption changes how the code is governed, not what runs.
3. **Classify every path before moving it.** Each directory is marked as *source*, *generated*, *excluded*, or *external*, and only source is adopted as-is.
4. **The test suite comes first.** No Rust service is written before the adopted suite runs in CI against the pinned Ruby code and its failures are recorded.
5. **Nothing secret enters the repo.** Secret declarations (metadata) may be adopted. Secret values, credentials, and anything under `data/` or `log/` are excluded and scanned for.

## Phases

### Phase 0: Pin and classify (1 week)

- Record the pin: `git_sha`, `inputs_ref`, `inputs_content_hash`, and `release_hash` from `metadata.json`. Verify the snapshot against `inputs_content_hash` if the hash scheme allows it. If not, record that the verification is not possible.
- Build the classification table. Initial draft:

| Path | Class | Action |
|---|---|---|
| `app/`, `lib/`, `config/` (except generated and secrets), `db/` (source files), `script/`, `packages/`, `sorbet/` | source | adopt |
| `config/kustomize/overlays/*/rendered` and similar | generated | do not adopt; regenerate in CI |
| `db/vschema/*.json`, `config/schema.*.graphql*` | generated | regenerate from source; keep the schema snapshot as contract (fundamentals 03, 06) |
| `db/*-structure.sql` | source of truth for the baseline | adopt; it feeds fundamental 03's baseline |
| `vendor/`, `node_modules/`, `tmp/`, `log/`, `data/` | external or excluded | do not adopt; rebuild from lockfiles |
| `config/moda/secrets/` | metadata only | adopt declarations after a scan confirms no values |
| `repositories/`, git object stores | excluded | do not adopt |

- Exit: every top-level path has a class and an owner.

### Phase 1: Adopt the test suite (2 to 4 weeks)

- Obtain the suite from its source repository at the pinned SHA. Record the source and the access path.
- Run it in CI against the pinned Ruby code. Use the existing `cibuild-*` scripts as the reference for how it was run, and keep the shard definitions.
- Record the baseline: pass, fail, and skip per test, committed as a file. This is the first parity artifact.
- Tag each test with the fundamental it covers (01 to 09). Tests that map to no fundamental go to a review queue, not to deletion.
- Quarantine failing tests with an owner and a deadline (fundamental 10, decision 11). A quarantined test still runs and is reported.
- Exit: the suite runs green or with a recorded, owned set of failures, and every test has a tag or a review item.

### Phase 2: Schema baseline (2 weeks)

- Generate the per-domain baseline from `db/*-structure.sql` (fundamental 03). Check it against `script/migrations-test` on a fresh MySQL 8.
- Confirm the Vitess keyspace and vindex mapping from `db/topology` and `db/vschema/` against `schema-domains.yml`.
- Resolve the open questions in fundamental 03 (collation, migration tool) before the baseline is frozen.
- Exit: a schema built from `schemas/` matches the Ruby production structure for every domain, with no unexplained diff.

### Phase 3: Inventory and ownership map (2 weeks)

- Produce one table that maps every legacy surface to a target:
  - 56 Procfile services (from `Procfile`) to a Rust service, a keep-in-Ruby decision, or a retire decision.
  - About 3,670 route lines (from `config/routes.rb`) to a target, using the routing table from fundamental 06.
  - About 658 job classes (from `app/jobs/`) to a domain and an outbox event (fundamental 08).
  - Teams and owners from `db/tableowners.yaml`.
- Each row has an owner, a target, and a status. Unassigned rows are reported weekly.
- Exit: no surface is unassigned.

### Phase 4: Freeze and govern (ongoing from Phase 1)

- New features in the legacy repo are paused. Only bug fixes, security fixes, and changes needed for parity are allowed. Each such change is tagged so the port can track it.
- `CODEOWNERS` is set from `tableowners.yaml` so each path has a reviewer.
- A parity-fix log records every legacy change made for the port, with a reason.

### Phase 5: First vertical slice (after Phases 1 to 3)

- Port `alive` (health) and one `git-bin` helper, following fundamental 10's parity process end to end: recorded traffic, the adopted tests, and shadow evaluation.
- Exit: the slice runs in shadow mode with zero disagreements over the agreed window. This is the proof that the process works before anything large is attempted.

## Consequences

- The port cannot start in earnest until Phase 1 is done. This is the main schedule risk.
- Keeping the legacy running means both systems are maintained during migration. The freeze in Phase 4 limits the cost.
- Excluding `vendor/` means the Rust build needs its own dependency lock. Gem and crate versions are mapped, not copied.
- Classifying generated files means some legacy review habits change: reviewers read source, not rendered output.

## Open questions

1. **Where is the test suite, and who can grant access?** This gates Phase 1. Source repository and access path are both unknown.
2. **Is the adoption a history import (keeping git history) or a snapshot at the pinned SHA?** History is more useful for blame and parity debugging, but costs more to set up.
3. **Can the `inputs_content_hash` in `metadata.json` be verified against the snapshot?** The scheme is not documented in this snapshot.
4. **Who owns the freeze decision in Phase 4?** The product team or the platform team.

## Depends on

- 03. Storage engine (Phase 2 baseline).
- 06. API surface (Phase 3 route table).
- 08. Background jobs (Phase 3 job mapping).
- 10. Testing (Phase 1 suite and parity sources).
- 11. Deployment and secrets (classification of config and secret metadata).

## Next fundamental

13. Ownership, governance, and decision records (how fundamentals are approved, changed, and superseded, and how open questions get closed).
