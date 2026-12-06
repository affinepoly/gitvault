// Reconstructed: packages/repos-list/types/repository-item.ts (type-only module, not in the bundle dump).
// Fields are the ones read by ReposList / ReposListItem; `toRepositoryItem` in
// src/views/shared/repository-item.ts maps REST repositories onto it.

export interface RepositoryItem {
  /** Repository name without the owner. */
  name: string;
  /** Owner login. */
  owner: string;
  /** Visibility label text: "Public", "Private", "Public archive", "Public template", ... */
  type: string;
  description: string;
  isFork: boolean;
  isAdminableByUser: boolean;
  primaryLanguage: { name: string; color: string } | null;
  /** License display name. */
  license: string | null;
  allTopics: string[];
  forksCount: number;
  starsCount: number;
  issueCount: number | null;
  pullRequestCount: number | null;
  lastUpdated: { hasBeenPushedTo: boolean; timestamp: string };
  /** Weekly commit counts for the sparkline, loaded lazily when absent. */
  participation?: number[];
}

export interface ReposListResults {
  repositories: RepositoryItem[];
  repositoryCount: number;
  pageCount: number;
}
