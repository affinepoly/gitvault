/*
 * The web editor at `edit/{ref}/{path}` and `new/{ref}/{dir}`, ported from the legacy frontend:
 * packages/code-view/components/blob-edit/BlobEditor.tsx (page bar with EditBreadcrumb, "Cancel
 * changes" and "Commit changes..."), BlobEditHeader.tsx (Edit / Preview segmented control, "Show
 * diff" for rendered files), EditorPreview.tsx and WebCommitDialog.tsx.
 * Changes:
 * - CodeMirror is replaced by a monospace textarea (no new dependencies); the gitignore / license /
 *   code of conduct pickers, spacing controls, side panels, workflow / dependabot / devcontainer
 *   editors, secret scanning and the Copilot popover are dropped.
 * - The Preview is computed in the browser: Markdown is rendered with the README renderer (no raw
 *   HTML), other files show a line diff against the original (legacy asks the server for both).
 * - Saving uses the REST API: `POST …/git/refs` for a new branch, then `PUT …/contents/{path}`.
 *   A rename is `PUT` of the new path followed by `DELETE` of the old one (two commits; legacy
 *   does it in one). "Propose changes" then opens the new pull request page for the branch.
 * - Server errors (protected branch rules, stale SHA, missing permission) are flashed in the
 *   dialog with the server's message, as legacy's FlashError does.
 */
import { Button, Checkbox, Flash, FormControl, SegmentedControl, TextInput, BranchName } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { GitBranchIcon } from '@primer/octicons-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';

import { ApiError } from '../../api';
import { createBranch, deleteFile, putFile } from '../../api/contents';
import { useApi } from '../../app/ApiContext';
import { blobPath, repoPath, treePath, type RepoLoc } from '../../app/paths';
import { Async, useAsync } from '../../components/common';
import { Breadcrumb, Separator } from '../../legacy/repos-breadcrumb/Breadcrumb';
import { useCurrentRepo } from '../../repos/RepoContext';
import { newPullPath } from '../../views/issues/paths';
import { isMarkdown, loadCode, type CodePayload } from '../data';
import { RenderedFile } from '../Readme';
import styles from './BlobEditor.module.css';
import { defaultCommitMessage, defaultNewBranchName, fileNameProblem, lineDiff } from './edit-helpers';
import { WebCommitDialog, type WebCommitDialogState } from './WebCommitDialog';

export function BlobEditView() {
  const { loc, repo } = useCurrentRepo();
  const { api } = useApi();
  const splat = useParams()['*'] ?? '';
  const isNewFile = /\/new(\/|$)/.test(useLocation().pathname.slice(repoPath(loc).length));
  const state = useAsync(async () => {
    const data = await loadCode(api, loc, splat, repo.default_branch);
    const branch = data.refType === 'branch' ? await api.branch(loc, data.ref).catch(() => null) : null;
    return { data, protectedBranch: !!branch?.protected };
  }, [api, loc, splat, repo.default_branch]);

  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <Async state={state} label="Loading file…">
        {({ data, protectedBranch }) =>
          data.refType !== 'branch' ? (
            <NotOnBranch loc={loc} data={data} />
          ) : !isNewFile && !data.blob ? (
            <Flash variant="danger">This path is a directory; choose a file to edit.</Flash>
          ) : !isNewFile && data.blob?.text === null ? (
            <Flash variant="warning">Binary files cannot be edited in the browser.</Flash>
          ) : (
            <BlobEditor key={`${data.ref}:${data.path}:${isNewFile}`} loc={loc} data={data} isNewFile={isNewFile} protectedBranch={protectedBranch} canPush={repo.permissions?.push ?? true} />
          )
        }
      </Async>
    </div>
  );
}

function NotOnBranch({ loc, data }: { loc: RepoLoc; data: CodePayload }) {
  return (
    <Blankslate border>
      <Blankslate.Visual>
        <GitBranchIcon size={24} />
      </Blankslate.Visual>
      <Blankslate.Heading>You must be on a branch to make or propose changes to this file</Blankslate.Heading>
      <Blankslate.SecondaryAction href={data.blob ? blobPath(loc, data.ref, data.path) : treePath(loc, data.ref, data.path)}>Back to the file</Blankslate.SecondaryAction>
    </Blankslate>
  );
}

type Tab = 'edit' | 'preview';

function BlobEditor({ loc, data, isNewFile, protectedBranch, canPush }: { loc: RepoLoc; data: CodePayload; isNewFile: boolean; protectedBranch: boolean; canPush: boolean }) {
  const { api, user } = useApi();
  const navigate = useNavigate();
  const original = isNewFile ? '' : (data.blob?.text ?? '');
  const originalPath = isNewFile ? '' : data.path;
  const folderPath = isNewFile ? data.path : data.path.split('/').slice(0, -1).join('/');
  const [fileName, setFileName] = useState(isNewFile ? '' : (data.path.split('/').pop() ?? ''));
  const [content, setContent] = useState(original);
  const [tab, setTab] = useState<Tab>('edit');
  const [showMarkdownDiff, setShowMarkdownDiff] = useState(false);

  const [dialogState, setDialogState] = useState<WebCommitDialogState>('closed');
  const [message, setMessage] = useState('');
  const [description, setDescription] = useState('');
  const [isQuickPull, setIsQuickPull] = useState(protectedBranch);
  const [prTargetBranch, setPRTargetBranch] = useState('');
  const [errorMessage, setErrorMessage] = useState<string>();
  const commitChangesRef = useRef<HTMLButtonElement>(null);
  const nameInputRef = useRef<HTMLInputElement>(null);
  const saved = useRef(false);
  const escaped = useRef(false);

  const newPath = [folderPath, fileName].filter(Boolean).join('/');
  const nameProblem = fileNameProblem(fileName) ?? (fileName.endsWith('/') ? 'File name is required.' : null);
  const dirty = content !== original || newPath !== originalPath;
  const commitDisabled = !!nameProblem || (!isNewFile && !dirty) || !canPush;
  const placeholderMessage = defaultCommitMessage({ isNewFile, fileName: newPath.split('/').pop() ?? '', oldPath: originalPath, newPath });
  const newBranchDefault = useMemo(() => defaultNewBranchName(user?.login ?? 'patch', data.refs.branches.map((b) => b.name)), [user?.login, data.refs.branches]);
  const richText = isMarkdown(fileName);

  useEffect(() => {
    if (isNewFile) nameInputRef.current?.focus();
  }, [isNewFile]);

  // Legacy navigationPrompt: warn before leaving the page with unsaved changes.
  useEffect(() => {
    if (!dirty) return;
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      if (saved.current) return;
      e.preventDefault();
    };
    window.addEventListener('beforeunload', onBeforeUnload);
    return () => window.removeEventListener('beforeunload', onBeforeUnload);
  }, [dirty]);

  useEffect(() => {
    document.title = `${isNewFile ? 'New file' : `Editing ${data.path}`} at ${data.ref} · ${loc.owner}/${loc.repo}`;
  }, [isNewFile, data.path, data.ref, loc]);

  const onSave = async () => {
    setDialogState('saving');
    setErrorMessage(undefined);
    const branch = isQuickPull ? prTargetBranch.trim() || newBranchDefault : data.ref;
    const subject = message.trim() || placeholderMessage;
    const fullMessage = description.trim() ? `${subject}\n\n${description.trim()}` : subject;
    try {
      if (isQuickPull) await createBranch(api, loc, branch, data.commit.sha);
      const renamed = !isNewFile && newPath !== originalPath;
      await putFile(api, loc, { path: newPath, content, message: fullMessage, branch, sha: isNewFile || renamed ? undefined : data.blob?.blob.sha });
      if (renamed && data.blob) await deleteFile(api, loc, { path: originalPath, sha: data.blob.blob.sha, message: fullMessage, branch });
      saved.current = true;
      setDialogState('closed');
      navigate(isQuickPull ? newPullPath(loc.owner, loc.repo, data.ref, branch) : blobPath(loc, branch, newPath));
    } catch (e) {
      setErrorMessage(e instanceof ApiError || e instanceof Error ? e.message : String(e));
      setDialogState('pending');
    }
  };

  const cancelUrl = isNewFile ? treePath(loc, data.ref, folderPath) : blobPath(loc, data.ref, originalPath);
  const screenReaderHeading = isNewFile ? `Creating a new file in ${loc.repo}` : `Editing ${fileName} in ${loc.repo}`;

  return (
    <>
      <h1 className="sr-only">{screenReaderHeading}</h1>
      {!canPush ? (
        <Flash variant="warning" className="mb-3">
          You need write access to this repository to commit changes.
        </Flash>
      ) : null}
      <div className={styles.Box}>
        <div className={styles.Box_5}>
          <div className={styles.Box_7}>
            <Breadcrumb id="file-name-editor-breadcrumb" path={folderPath} repo={loc} commitish={data.ref} isFolder={false} />
            <div className={styles.Box_8}>
              <Separator />
              <TextInput
                aria-label="File name"
                aria-describedby="file-name-editor-breadcrumb"
                aria-invalid={fileName !== '' && !!nameProblem}
                disabled={tab === 'preview'}
                onChange={(e) => setFileName(e.target.value)}
                value={fileName}
                ref={nameInputRef}
                placeholder="Name your file..."
                className={styles.TextInput}
              />
              <div className={styles.Box_9}>in</div>
              <BranchName as={Link} to={treePath(loc, data.ref)}>
                {data.ref}
              </BranchName>
            </div>
          </div>
        </div>
        <div className={styles.Box_1}>
          <Button as={Link} to={cancelUrl} className={styles.Button_1}>
            Cancel changes
          </Button>
          <Button
            disabled={commitDisabled}
            onClick={() => {
              setErrorMessage(undefined);
              setDialogState('pending');
            }}
            variant="primary"
            ref={commitChangesRef}
            className={styles.Button}
            data-testid="open-commit-dialog-button"
          >
            Commit changes...
          </Button>
        </div>
      </div>
      {fileName !== '' && nameProblem ? (
        <Flash variant="danger" className="mb-3">
          {nameProblem}
        </Flash>
      ) : null}

      <div className={styles.Editor}>
        <div className={styles.Header}>
          <SegmentedControl size="small" aria-label="Edit mode" onChange={(i) => setTab(i === 0 ? 'edit' : 'preview')} className={styles.SegmentedControl}>
            <SegmentedControl.Button selected={tab === 'edit'}>Edit</SegmentedControl.Button>
            <SegmentedControl.Button selected={tab === 'preview'}>Preview</SegmentedControl.Button>
          </SegmentedControl>
          {richText && tab === 'preview' && !isNewFile ? (
            <FormControl>
              <Checkbox checked={showMarkdownDiff} onChange={() => setShowMarkdownDiff(!showMarkdownDiff)} />
              <FormControl.Label className={styles.FormControl_Label}>Show diff</FormControl.Label>
            </FormControl>
          ) : null}
        </div>
        {tab === 'edit' ? (
          <textarea
            className={styles.Textarea}
            aria-label={`Editing ${fileName || 'new file'} file contents`}
            value={content}
            onChange={(e) => setContent(e.target.value)}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            onKeyDown={(e) => {
              // Tab inserts a tab (as in CodeMirror); Escape then Tab leaves the editor.
              if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey && !escaped.current) {
                e.preventDefault();
                const t = e.currentTarget;
                const { selectionStart: s, selectionEnd: end } = t;
                const next = `${content.slice(0, s)}\t${content.slice(end)}`;
                setContent(next);
                requestAnimationFrame(() => t.setSelectionRange(s + 1, s + 1));
              }
              escaped.current = e.key === 'Escape';
            }}
          />
        ) : (
          <EditorPreview loc={loc} refName={data.ref} folderPath={folderPath} fileName={fileName} original={original} content={content} rendered={richText && !showMarkdownDiff} />
        )}
      </div>

      {dialogState !== 'closed' ? (
        <WebCommitDialog
          refName={data.ref}
          placeholderMessage={placeholderMessage}
          message={message}
          setMessage={setMessage}
          description={description}
          setDescription={setDescription}
          isQuickPull={isQuickPull}
          setIsQuickPull={setIsQuickPull}
          prTargetBranch={prTargetBranch}
          setPRTargetBranch={setPRTargetBranch}
          defaultNewBranchName={newBranchDefault}
          protectedBranch={protectedBranch}
          dialogState={dialogState}
          setDialogState={setDialogState}
          onSave={() => void onSave()}
          errorMessage={errorMessage}
          returnFocusRef={commitChangesRef}
        />
      ) : null}
    </>
  );
}

function EditorPreview(p: { loc: RepoLoc; refName: string; folderPath: string; fileName: string; original: string; content: string; rendered: boolean }) {
  const diff = useMemo(() => (p.rendered ? [] : lineDiff(p.original, p.content)), [p.rendered, p.original, p.content]);
  if (p.rendered) {
    return p.content.trim() ? (
      <div className={styles.Preview}>
        <RenderedFile loc={p.loc} refName={p.refName} dir={p.folderPath} name={p.fileName} text={p.content} />
      </div>
    ) : (
      <div className={styles.PreviewMessage}>Nothing to preview</div>
    );
  }
  if (!diff.some((l) => l.type !== 'context')) return <div className={styles.PreviewMessage}>No changes to show.</div>;
  return (
    <div className={styles.Diff} tabIndex={0} aria-label="Diff of your changes">
      <table className={styles.DiffTable}>
        <tbody>
          {diff.map((l, i) => (
            <tr key={i} className={l.type === 'add' ? styles.add : l.type === 'del' ? styles.del : undefined}>
              <td className={styles.DiffNum}>{l.oldNo ?? ''}</td>
              <td className={styles.DiffNum}>{l.newNo ?? ''}</td>
              <td className={styles.DiffCode}>
                {l.type === 'add' ? '+' : l.type === 'del' ? '-' : ' '}
                {l.text}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
