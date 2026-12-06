# Parity inventory (work in progress)

What the Rust rewrite still lacks compared with the legacy application, and
what is needed from it. Produced by an independent, read-only review of
`/work/decoded` (legacy) against this repository; every claim cites code.

This is a partial snapshot: the REST route inventory (`rest/`) and the roadmap
are still being written and will be added, and this index replaced, when the
review completes.

- `review-findings.md`: review of committed code (security, exposed surface,
  parity mismatches, tests, duplication)
- `persistence.md`: legacy tables vs `schemas/` and MySQL adapters
- `backend/`: non-REST areas (jobs, GraphQL, git transports, email, search,
  webhooks, rate limiting, billing, enterprise admin, configuration, flags)
- `frontend/`: legacy UI packages vs `web/` by area
