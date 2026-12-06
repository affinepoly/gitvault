# legacy-routes

`legacy_routes.tsv` lists every Sinatra route (HTTP verb + pattern) that the legacy Ruby
API in `/work/decoded/app/api` defines. `extract.py` builds it from a static scan of every
`*.rb` file under `app/api`, including subdirectories. It never runs the Ruby app and has no
dependencies beyond the Python 3 standard library.

## Regenerate

```sh
python3 tools/legacy-routes/extract.py /work/decoded > tools/legacy-routes/legacy_routes.tsv
```

Run it from the repository root. The script prints warnings on stderr for any route it saw but
could not capture. Right now it prints exactly one: the Twirp route described below.

## Format

The file is tab-separated. The first line is a header that starts with `#`. Rows are sorted by
source file, then by line number.

```
VERB<TAB>KIND<TAB>PATTERN<TAB>SOURCE
```

- `VERB`: the HTTP method in upper case. There are no implicit `HEAD` rows: Sinatra answers
  `HEAD` for every `GET` route, and the consumer handles that.
- `KIND`: `path` means a Sinatra string pattern, copied as written (for example
  `/repositories/:repository_id/git/refs/*` or `/repositories/:repository_id/contents(/*)?`).
  `regex` means the body of a `%r{...}` literal, copied as written. If the literal had trailing
  flags, they appear after a `/`, as in `body/i`. No route uses flags today.
- `PATTERN`: the path or regex itself.
- `SOURCE`: where the route is defined, as `app/api/<file>.rb:<line>`.

A definition with several verbs (`verbs :patch, :post, "/x"`) or several paths produces one row
for each verb and path combination. All rows from one definition share the same `SOURCE`.

## Known gaps and caveats

- `app/api/internal/twirp.rb`: `def self.mount(handler_class)` defines
  `POST /internal/twirp/#{service_full_name}/*` once for each `mount ...Handler` line (about 220
  of them). The pattern depends on runtime values, so it is not in the TSV. Allow-list
  `/internal/twirp/*` instead.
- Some routes only exist under certain conditions, but the TSV includes them unconditionally:
  - `app/api/billing.rb` and `app/api/staff/entitlements.rb`: inside `unless GitVault.enterprise?`
  - `app/api/internal/package_registry.rb:7`: inside `if PackageRegistryHelper.gves_registry_enabled?`
- `GET /repositories/:repository_id/contents(/*)?` is defined in two places:
  `reposd_proxy.rb:133` and `repository_contents.rb:102`.
- `repository_activity_stars.rb` and `repository_activity_subscriptions.rb` use
  `register Api::App::MultiRoute`. They still use the plain `get`/`put`/`delete` forms, so
  their routes are captured.
