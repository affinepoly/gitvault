/*
 * Legacy packages/code-view-shared/components/AddFileDropdownButton.tsx: "Add file" menu with
 * "Create new file" (`new/{ref}/{path}`). "Upload files" is dropped (no upload endpoint).
 * Hidden unless the viewer can push and a branch is shown, as legacy's `canEdit`.
 */
import { PlusIcon, TriangleDownIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Button } from '@primer/react';
import { Link } from 'react-router-dom';

import { repoPath, segs, type RepoLoc } from '../../app/paths';

export const newFilePath = (loc: RepoLoc, ref: string, dir: string): string => `${repoPath(loc)}/new/${segs(ref)}${dir ? `/${segs(dir)}` : ''}`;

export function AddFileButton({ loc, refName, path, canEdit }: { loc: RepoLoc; refName: string; path: string; canEdit: boolean }) {
  if (!canEdit) return null;
  return (
    <div>
      <h2 className="sr-only">Add file</h2>
      <ActionMenu>
        <ActionMenu.Anchor>
          <Button aria-label="Add file" trailingVisual={TriangleDownIcon}>
            Add file
          </Button>
        </ActionMenu.Anchor>
        <ActionMenu.Overlay>
          <ActionList>
            <ActionList.LinkItem as={Link} to={newFilePath(loc, refName, path)}>
              <ActionList.LeadingVisual>
                <PlusIcon />
              </ActionList.LeadingVisual>
              Create new file
            </ActionList.LinkItem>
          </ActionList>
        </ActionMenu.Overlay>
      </ActionMenu>
    </div>
  );
}
