// Legacy source: packages/repository-projects/components/projects/types (missing from the dump; reconstructed
// from its uses in ProjectRow, ProjectList, RepositoryProjectsPage and queries/projects.ts).

/** One row of the repository projects index. */
export interface Project {
  id: number
  number: number
  title: string
  shortDescription: string | null
  /** Link to the project (a `#/...` route here). */
  url: string
  public: boolean
  updatedAt: string | null
  viewerCanWrite: boolean
  viewerCanCopy: boolean
  viewerCanCopyAsTemplate: boolean
  /** Owner login of the project. */
  owner: string
  projectOwnerIsOrganization: boolean
}

/**
 * Hidden-field bundle for the Rails "New project" form. There is no project creation
 * endpoint yet, so pages pass `null` and the CTA stays hidden.
 */
export interface NewProjectAction {
  csrfToken: string
  defaultTitle: string
}
