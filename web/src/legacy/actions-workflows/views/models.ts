/**
 * Legacy source: packages/actions-workflows/views/models.ts (missing from the dump; reconstructed
 * from its uses in the sidebar hooks and components). The legacy payload came from the Rails
 * workflows layout route; we build it from `GET /repos/{o}/{r}/actions/workflows`.
 */
export interface Workflow {
  id: number
  name: string
  /** Workflow file path, e.g. `.gitvault/workflows/ci.yml`. */
  path: string
  /** Route path when it differs from the file path (dynamic workflows). */
  routePath?: string
  state: string
}
