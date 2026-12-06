/*
 * Interim ref selector with the props of the legacy packages/ref-selector/RefSelector.tsx
 * (button with branch/tag icon and the ref name, menu of branches and tags). To be replaced by
 * the full port (branch/tag tabs, filter, virtual list, footer).
 */
import { GitBranchIcon, TagIcon, TriangleDownIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Button, type ButtonProps } from '@primer/react';
import { useNavigate } from 'react-router-dom';
import type { RepoRefs } from '../../repos/use-refs';

export interface RefSelectorProps {
  currentCommitish: string;
  defaultBranch: string;
  refs: RepoRefs;
  selectedRefType?: 'branch' | 'tag' | 'tree';
  /** Router path to open for a ref. */
  getHref: (ref: string) => string;
  size?: ButtonProps['size'];
  buttonClassName?: string;
  idEnding?: string;
}

export function RefSelector({ currentCommitish, defaultBranch, refs, selectedRefType = 'branch', getHref, size, buttonClassName, idEnding = 'ref-selector' }: RefSelectorProps) {
  const navigate = useNavigate();
  const label = selectedRefType === 'tree' ? currentCommitish.slice(0, 7) : currentCommitish;
  return (
    <ActionMenu>
      <ActionMenu.Anchor>
        <Button
          id={`ref-picker-${idEnding}`}
          size={size}
          className={buttonClassName}
          leadingVisual={selectedRefType === 'tag' ? TagIcon : GitBranchIcon}
          trailingAction={TriangleDownIcon}
          aria-label={`${currentCommitish} ${selectedRefType}`}
          style={{ maxWidth: 260 }}
        >
          <span className="css-truncate-target" style={{ maxWidth: 180, display: 'inline-block', overflow: 'hidden', textOverflow: 'ellipsis', verticalAlign: 'bottom' }}>
            {label}
          </span>
        </Button>
      </ActionMenu.Anchor>
      <ActionMenu.Overlay width="medium">
        <ActionList selectionVariant="single">
          <ActionList.Group>
            <ActionList.GroupHeading>Branches</ActionList.GroupHeading>
            {refs.branches.map((b) => (
              <ActionList.Item key={b.name} selected={b.name === currentCommitish} onSelect={() => void navigate(getHref(b.name))}>
                {b.name}
                {b.name === defaultBranch ? <ActionList.TrailingVisual>default</ActionList.TrailingVisual> : null}
              </ActionList.Item>
            ))}
          </ActionList.Group>
          {refs.tags.length ? (
            <ActionList.Group>
              <ActionList.GroupHeading>Tags</ActionList.GroupHeading>
              {refs.tags.map((t) => (
                <ActionList.Item key={t.name} selected={t.name === currentCommitish} onSelect={() => void navigate(getHref(t.name))}>
                  {t.name}
                </ActionList.Item>
              ))}
            </ActionList.Group>
          ) : null}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
}
