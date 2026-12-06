/** Response shapes of the GitVault REST API (legacy-compatible JSON). */
export interface LegacyErrorBody { message: string; documentation_url?: string; status?: string }
export interface RateLimit { limit: number | null; remaining: number | null; used: number | null; reset: number | null; resource: string | null }
export interface ShaUrl { sha: string; url: string }
export interface Actor { name: string; email: string; date: string }
export interface InnerCommit { author: Actor; committer: Actor; message: string; tree: ShaUrl; url: string; comment_count: number }
export interface Commit { sha: string; node_id: string; commit: InnerCommit; url: string; html_url: string; parents: { sha: string; url: string; html_url: string }[] }
export interface ShortBranch { name: string; commit: ShaUrl; protected: boolean }
export interface Branch { name: string; commit: Commit; protected: boolean }
export interface Ref { ref: string; node_id: string; url: string; object: { sha: string; type: string; url: string } }
export interface TreeEntry { path: string; mode: string; type: 'blob' | 'tree' | 'commit'; sha: string; size?: number; url?: string }
export interface Tree { sha: string; url: string; tree: TreeEntry[]; truncated: boolean }
export interface Blob { sha: string; node_id: string; size: number; url: string; content: string; encoding: string }
export interface FileChange { sha: string | null; filename: string; status: string; additions: number; deletions: number; changes: number; patch?: string; previous_filename?: string }
export interface Comparison { status: string; ahead_by: number; behind_by: number; total_commits: number; base_commit: Commit; merge_base_commit: Commit; commits: Commit[]; files?: FileChange[] }
export interface Release { id: number; tag_name: string; target_commitish: string; name: string | null; body: string | null; draft: boolean; prerelease: boolean; created_at: string; published_at: string | null; html_url: string; tarball_url: string | null; zipball_url: string | null }
export interface Repo { id: number; name: string; full_name: string; description: string | null; private: boolean; default_branch: string; html_url: string; owner: { login: string }; visibility?: string }
