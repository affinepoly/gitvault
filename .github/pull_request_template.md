## What and why

<!-- What does this change, and why? Link the issue it addresses (e.g. "Fixes #123"). -->

## How it was tested

<!-- Commands you ran and what you checked by hand. Screenshots for web interface changes. -->

- [ ] `cargo test --workspace`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] Web: `npm run typecheck && npm run lint && npm test` (if `web/` changed)
- [ ] MySQL suites with `--ignored` (if storage changed)
- [ ] `tools/legacy-routes/unserved.tsv` updated (if a route became served)

## Checklist

- [ ] User-visible changes are listed under `## [Unreleased]` in `CHANGELOG.md`
- [ ] New public items have rustdoc (`# Parameters:` / `# Returns` / `# Errors` where they apply)
- [ ] No secrets, tokens or connection URLs in code, logs or test output
