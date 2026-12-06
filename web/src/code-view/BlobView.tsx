/*
 * File view after the legacy packages/code-view/components/BlobViewContent.tsx and the blob
 * header (packages/code-view/components/headers): a bordered box with a header (Code/Preview
 * segmented control, line count and size, Raw / copy / download / edit buttons) and the file in
 * a table with line numbers (legacy react-code-lines). Stubs: Blame and Raw need backend
 * support (no blame API, raw host not served). The pencil opens the web editor (`edit/{ref}/{path}`)
 * on a branch the viewer can push to; otherwise it is disabled with legacy's `editTooltip`.
 */
import { useCopyToClipboard } from '../components/copy';
import { CheckIcon, CopyIcon, DownloadIcon, PencilIcon } from '@primer/octicons-react';
import { Button, ButtonGroup, IconButton, SegmentedControl, Tooltip } from '@primer/react';
import { useMemo, useState } from 'react';
import { Link } from 'react-router-dom';

import type { Blob, TreeEntry } from '../api';
import { repoPath, segs, type RepoLoc } from '../app/paths';
import { isMarkdown } from './data';
import { RenderedFile } from './Readme';
import styles from './BlobView.module.css';

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} Bytes`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10240 ? 2 : 1).replace(/\.?0+$/, '')} KB`;
  return `${(n / 1024 / 1024).toFixed(2).replace(/\.?0+$/, '')} MB`;
}

/** Legacy headerInfo.editTooltip and whether the edit button is enabled. */
export function editState(refType: 'branch' | 'tag' | 'tree', canPush: boolean, binary: boolean): { canEdit: boolean; tooltip: string } {
  if (refType !== 'branch') return { canEdit: false, tooltip: 'You must be on a branch to make or propose changes to this file' };
  if (!canPush) return { canEdit: false, tooltip: 'You need write access to edit this file' };
  if (binary) return { canEdit: false, tooltip: 'Binary files cannot be edited in the browser' };
  return { canEdit: true, tooltip: 'Edit this file' };
}

export function BlobView({
  loc,
  refName,
  refType,
  canPush,
  path,
  entry,
  blob,
  text,
}: {
  loc: RepoLoc;
  refName: string;
  refType: 'branch' | 'tag' | 'tree';
  canPush: boolean;
  path: string;
  entry: TreeEntry;
  blob: Blob;
  text: string | null;
}) {
  const edit = editState(refType, canPush, text === null);
  const { copied, copy } = useCopyToClipboard();
  const name = path.split('/').pop() ?? path;
  const dir = path.split('/').slice(0, -1).join('/');
  const renderable = text !== null && isMarkdown(name);
  const [view, setView] = useState<'preview' | 'code'>(renderable ? 'preview' : 'code');
  const lines = useMemo(() => (text === null ? [] : text.replace(/\n$/, '').split('\n')), [text]);
  const loc_ = lines.filter((l) => l.trim() !== '').length;
  const download = () => {
    if (text === null) return;
    const url = URL.createObjectURL(new window.Blob([text], { type: 'text/plain' }));
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <section className={styles.Box} aria-labelledby="file-name-id">
      <h2 className="sr-only" id="file-name-id">
        {name}
      </h2>
      <div className={styles.Header}>
        <div className={styles.HeaderLeft}>
          <SegmentedControl aria-label="File view" size="small" onChange={(i) => setView(renderable ? (i === 0 ? 'preview' : 'code') : 'code')}>
            {renderable ? <SegmentedControl.Button selected={view === 'preview'}>Preview</SegmentedControl.Button> : null}
            <SegmentedControl.Button selected={view === 'code'}>Code</SegmentedControl.Button>
            <SegmentedControl.Button disabled aria-disabled="true" title="Blame is not available yet">
              Blame
            </SegmentedControl.Button>
          </SegmentedControl>
          <div className={styles.Meta} data-testid="blob-size">
            {text === null ? null : (
              <span>
                {lines.length} lines ({loc_} loc) ·{' '}
              </span>
            )}
            <span>{formatBytes(entry.size ?? blob.size)}</span>
          </div>
        </div>
        <div className={styles.HeaderRight}>
          <ButtonGroup>
            <Button size="small" inactive aria-description="The raw file host is not served yet" data-testid="raw-button">
              Raw
            </Button>
            <Tooltip text="Copy raw file">
              <IconButton size="small" icon={copied ? CheckIcon : CopyIcon} aria-label={copied ? 'Copied!' : 'Copy raw content'} disabled={text === null} onClick={() => text !== null && void copy(text)} />
            </Tooltip>
            <Tooltip text="Download raw file">
              <IconButton size="small" icon={DownloadIcon} aria-label="Download raw content" disabled={text === null} onClick={download} />
            </Tooltip>
          </ButtonGroup>
          {edit.canEdit ? (
            <IconButton as={Link} to={`${repoPath(loc)}/edit/${segs(refName)}/${segs(path)}`} size="small" variant="invisible" icon={PencilIcon} aria-label={edit.tooltip} tooltipDirection="nw" data-testid="edit-button" />
          ) : (
            <IconButton size="small" variant="invisible" icon={PencilIcon} aria-label={edit.tooltip} disabled />
          )}
        </div>
      </div>
      {text === null ? (
        <div className={styles.Binary}>Binary file not shown.</div>
      ) : view === 'preview' ? (
        <div className={styles.Preview}>
          <RenderedFile loc={loc} refName={refName} dir={dir} name={name} text={text} />
        </div>
      ) : (
        <div className={styles.Code} tabIndex={0} aria-label="File contents">
          <table className={styles.Lines}>
            <tbody>
              {lines.map((l, i) => (
                <tr key={i} id={`L${i + 1}`}>
                  <td className={styles.Num} data-line-number={i + 1} />
                  <td className={styles.Line}>{l || '\n'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
