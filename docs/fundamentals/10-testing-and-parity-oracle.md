# 10. Testing strategy and the parity oracle

Status: Proposed
Source analyzed: `/work/decoded`. Findings:
- The snapshot has **no top-level `test/` or `spec/` directory**. A search for `*_test.rb` and `*_spec.rb` outside `vendor/` returns 9 files, mostly under `packages/` and `script/`. The main Ruby test suite is not in this snapshot.
- `Gemfile` lists `minitest`, `rspec`, `factory_bot_rails`, `vcr` 6.4.0, and `webmock`. These are the intended test tools, but their tests are absent.
- `script/migrations-test` drops and recreates the test database and applies all migrations (`db:test:load_initial_structure`). It checks that structure files are not deleted.
- `script/cibuild-*` contains about 100 CI entry points, including `cibuild-github-fast`, `graphql-schema-test`, and `migrations-test`.
- Recorded HTTP cassettes are possible through VCR, but none were found in this snapshot.

## What the current design does

- Tests are in Minitest and RSpec, using factories and recorded HTTP. The suite is large and split into many CI shards (`cibuild-github-*`).
- The `migrations-test` script checks the schema by replaying migrations, not by comparing against the production structure.
- Shard selection (`find-tests-for-ci`, `find-changed-tests-for-ci`) runs only tests affected by a change, which keeps CI fast but depends on an accurate dependency map.
- Behavior is verified mostly through the integration path, against a real MySQL and real services.

## Problems

1. **The oracle is not in the snapshot.** Without the existing tests, the Rust port has no executable description of current behavior except the code itself.
2. **Migration tests check the wrong thing.** Replaying migrations proves they run, not that the result matches what production uses (fundamental 03 replaces migration history with a baseline).
3. **Recorded HTTP drifts.** VCR cassettes record a request and response at one point in time and hide changes in upstream services.
4. **Test selection hides gaps.** A test that is not in the changed set never runs on that change, so coverage depends on the dependency map being right.
5. **Mocks hide transaction semantics.** A mocked database cannot show the behavior that fundamental 01 relies on (CAS, rollback, shielded commit).

## Decision

1. **Every fundamental has an invariant test.** Each of fundamentals 01 to 09 names one or more invariants, and each invariant has an automated test that fails if it breaks. A fundamental is not "done" without these tests. Example: fundamental 01's "a CAS failure writes nothing to the database" is an integration test.
2. **Three test layers.**
   - **Unit:** pure domain functions (`authorize`, `RefName`, `Oid`, `shard_for`, `UpdateRef`). Run on every commit.
   - **Property:** `proptest` for properties that must hold over all inputs. Examples: placement is deterministic and in range (fundamental 02); credential scopes never widen permissions (fundamental 07); a retried command with the same key has one effect (fundamental 08).
   - **Integration:** real MySQL 8 (the same major version as production, fundamental 03) and a real git repository. No mocked storage. The schema comes from the generated baseline, not a hand-written copy.
3. **Fault injection for the critical paths.** Each of these is an integration test, not a manual drill:
   - kill the process between the git CAS and the database commit (fundamental 01), then check the reconciler repairs the gap;
   - inject `Deadlock` (fundamental 04) and check the bounded retry;
   - deliver an outbox event twice (fundamental 08) and check the consumer's effect happens once;
   - expire a deadline mid-request (fundamental 05) and check the commit still completes or rolls back cleanly.
4. **The parity oracle has three sources, in order of trust.**
   1. **Recorded production traffic, redacted.** Real requests and responses are captured at the edge (fundamental 06), with secrets and personal data stripped before storage. Replayed against each migrated route. This is the main oracle.
   2. **Golden fixtures from the Ruby app.** A fixed corpus of inputs run through the Ruby code, with outputs stored in the repo. This needs a running Ruby environment, which is out of scope for the current phase, so it is an open question, not a default.
   3. **Git behavior from the real git CLI.** Ref, pack, and hook outputs are compared with the `git` binary, not with Ruby output.
5. **Shadow evaluation is the production oracle.** The shadow mode from fundamentals 06 and 07 runs the Rust and Ruby paths on the same request and logs disagreements. Zero disagreements over a fixed window is the cutover condition.
6. **Schema tests compare against structure, not history.** CI generates the schema from `schemas/` and diffs it against the baseline and the vschema output (fundamental 03). A migration that changes the baseline without a new migration file fails the build.
7. **Contract tests for the API.** The GraphQL schema diff and the REST route table from fundamental 06 run on every change.
8. **Lint-level tests.** The rules from earlier fundamentals are checked by tools, not reviewers: metric label names (09), `disallowed_methods` and `await_holding_lock` (05), `unsafe` review (05), the schema rules (03).
9. **No test uses production data.** Test data is synthetic. Repositories, users, and tokens are generated. Recorded traffic is used only in the parity environment, under its own access controls.
10. **Coverage is not a target.** The target is that each invariant has a test. A coverage number can be high and still miss an invariant.
11. **Flaky tests are fixed or removed within one day.** A flaky test blocks the merge that surfaced it, and is quarantined only with an owner and a deadline.
12. **Test selection runs full suites on the domain layer.** Changed-files selection is allowed for leaf services, but the critical path (01, 02, 07, 08) always runs in full.

## Consequences

- The port cannot be validated against the current test suite until that suite is available. This is the main blocker.
- Integration tests with real MySQL and git are slower. The fast path is unit and property tests.
- Recorded traffic requires a redaction pipeline, which is a project in itself.
- Shadow evaluation adds load and needs a budget.

## Open questions

1. **Where is the Ruby test suite?** It is not in this snapshot. Without it, the parity oracle rests on recorded traffic and fixtures alone. Please provide the test directories or confirm they are not available.
2. **Can golden fixtures be generated from the Ruby app in a separate environment?** This is out of scope for now, since the Ruby app is not being run here, but it decides whether source 2 of the oracle exists.
3. **Redaction rules for recorded traffic.** Who signs off on what is stripped, and where recordings are stored.
4. **Property-test budgets.** How many cases per property in CI, and how many in a nightly run.

## Depends on

- 01 through 09 (each fundamental contributes invariants).
- 03. Storage engine (schema generation and the real-MySQL integration environment).
- 06. API surface (recorded traffic and contract tests).

## Next fundamental

11. Deployment, configuration, and secrets (how a Rust service is configured, how secrets are supplied, and how the strangler proxy is deployed).

## Addendum: legacy adoption (from the user)

The Ruby test suite is unavailable because this is a legacy repository, and the user wants to adopt it. This changes the plan:

- **Adopt the legacy suite as the oracle, not as a reference.** Once it is brought into the new repository, its tests are the executable description of current behavior. Each test is tagged with the fundamental it exercises, and tests that cannot be mapped to a fundamental are reviewed rather than dropped.
- **Adoption is the first milestone.** Before any Rust service is built, the suite must run in CI against the Ruby code it covers. Its failures are the baseline.
- **Open question 1 is answered in part.** The suite is missing from this snapshot, but the adoption will bring it in. Its source location, and the access needed to pull it, must still be confirmed.
- **Recorded traffic and fixtures remain** as secondary sources, for behavior the suite does not cover.

Fundamental 12 covers how the adoption is sequenced.
