/**
 * Writes behind the web editor and the branch picker's "Create branch":
 * `POST …/git/refs`, `PUT …/contents/{path}` and `DELETE …/contents/{path}`.
 * Errors are `ApiError`s carrying the server's `message` and `errors` (for example a
 * protected-branch rejection), so callers flash `error.message` as is.
 */
import type { Client } from './client';
import { encPath, repoBase, type RepoRef } from './client';
import { send } from './http';

/** UTF-8 text to base64 (the contents API body encoding). */
export function utf8ToBase64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let bin = '';
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}

export interface GitRefResult {
  ref: string;
  object: { sha: string; type: string };
}

/** Create `refs/heads/{name}` at `sha`. */
export const createBranch = (api: Client, r: RepoRef, name: string, sha: string): Promise<GitRefResult> =>
  send<GitRefResult>(api, 'POST', `${repoBase(r)}/git/refs`, { ref: `refs/heads/${name}`, sha });

export interface ContentsWriteResult {
  content: { path: string; sha: string; html_url?: string } | null;
  commit: { sha: string; html_url?: string };
}

export interface PutFileOptions {
  path: string;
  /** New file content (text). */
  content: string;
  message: string;
  branch: string;
  /** Blob SHA of the file being replaced; omit to create a file. */
  sha?: string;
}

export const putFile = (api: Client, r: RepoRef, o: PutFileOptions): Promise<ContentsWriteResult> =>
  send<ContentsWriteResult>(api, 'PUT', `${repoBase(r)}/contents/${encPath(o.path)}`, {
    message: o.message,
    content: utf8ToBase64(o.content),
    branch: o.branch,
    ...(o.sha ? { sha: o.sha } : {}),
  });

export const deleteFile = (api: Client, r: RepoRef, o: { path: string; sha: string; message: string; branch: string }): Promise<ContentsWriteResult> =>
  send<ContentsWriteResult>(api, 'DELETE', `${repoBase(r)}/contents/${encPath(o.path)}`, { message: o.message, sha: o.sha, branch: o.branch });
