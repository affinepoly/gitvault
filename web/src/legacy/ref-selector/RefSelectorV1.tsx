/*
 * Imported from the legacy frontend: packages/ref-selector/RefSelectorV1.tsx
 * (+ RefSelectorV1.module.css, unchanged). Changes: refs are filtered from the `refs` prop
 * (local use-refs.ts) instead of fetched, so the loading/failed states are gone; branch and
 * tag creation (CreateRefAction, CheckTagNameDialog, CreateTagDialog, "Create new tag", pending
 * tag) is dropped, there is no write API; the "View all" links are router `Link`s to
 * `branchesHref`/`tagsHref` (default: branches/refs page of the current repository) instead of
 * `repositoryPath(...)` hrefs; Primer `Heading` -> plain `h2`; `@gitvault-ui/aria-live` -> local
 * shim; `useFocusZone` and `closeOnSelect` default to true (navigation no longer reloads).
 */
import { SearchIcon, XIcon } from '@primer/octicons-react';
import { ActionList, IconButton, TextInput } from '@primer/react';
import { useFeatureFlag } from '@primer/react/experimental';
import { clsx } from 'clsx';
import { startTransition, use, useCallback, useEffect, useId, useRef, useState } from 'react';
import { Link } from 'react-router-dom';

import { branchesPath, refsPath } from '../../app/paths';
import { RepoCtx } from '../../repos/RepoContext';
import { announce } from '../shims/aria-live';
import { defaultTypes, type RefSelectorProps, type RefType, RefTypePanels, RefTypeTabs } from './RefSelector';
import { RefSelectorAnchoredOverlay } from './RefSelectorAnchoredOverlay';
import { RefSelectorFooter } from './RefSelectorFooter';
import styles from './RefSelectorV1.module.css';
import { RefsList } from './RefsList';
import { type RefsState, useRefs } from './use-refs';

export function RefSelectorV1(props: RefSelectorProps) {
  // This reads Primer's local component flag context.
  const controlledPanelsEnabled = useFeatureFlag('primer_react_underline_panels_controlled');
  const {
    ariaDescribedBy,
    ariaLabelledBy,
    ariaLabel,
    refs: repoRefs,
    types,
    onOpenChange,
    size,
    variant,
    onRefTypeChanged,
    currentCommitish,
    onSelectItem,
    selectedRefType,
    buttonClassName,
    buttonText,
    persistButtonText,
    buttonPrefix,
    showIcon,
    allowResizing,
    idEnding,
    useFocusZone = true,
    disabled,
    anchoredOverlayProps,
    renderAnchor,
    actionListDescription,
  } = props;
  const [filterText, setFilterText] = useState('');
  const inputRef = useRef<HTMLInputElement>(null);
  const anchorRef = useRef<HTMLButtonElement>(null);

  const normalizedSelectedRefType = selectedRefType === 'tree' ? 'branch' : selectedRefType;
  const displayCommitish = selectedRefType === 'tree' ? currentCommitish.slice(0, 7) : currentCommitish;

  const [overlayOpen, setOverlayOpen] = useState(false);
  const [refType, setRefType] = useState<RefType>(normalizedSelectedRefType ?? (types ?? defaultTypes)[0] ?? 'branch');
  const descriptionId = useId();

  const refsState = useRefs(repoRefs, refType, filterText);

  const changeRefType = useCallback(
    (newRefType: RefType) => {
      setRefType(newRefType);
      onRefTypeChanged?.(newRefType);
    },
    [setRefType, onRefTypeChanged],
  );

  const closeRefSelector = useCallback(() => setOverlayOpen(false), []);

  return (
    <RefSelectorAnchoredOverlay
      ariaDescribedBy={actionListDescription ? descriptionId : ariaDescribedBy}
      ariaLabelledBy={ariaLabelledBy}
      ariaLabel={ariaLabel}
      refType={refType}
      displayCommitish={displayCommitish}
      size={size}
      variant={variant}
      onOpenChange={onOpenChange}
      inputRef={inputRef}
      anchorRef={anchorRef}
      overlayOpen={overlayOpen}
      onOverlayChange={setOverlayOpen}
      buttonClassName={buttonClassName}
      buttonText={buttonText}
      persistButtonText={persistButtonText}
      buttonPrefix={buttonPrefix}
      showIcon={showIcon}
      allowResizing={allowResizing}
      idEnding={idEnding}
      useFocusZone={useFocusZone}
      controlledPanelsEnabled={controlledPanelsEnabled}
      disabled={disabled}
      anchoredOverlayProps={anchoredOverlayProps}
      renderAnchor={renderAnchor}
    >
      <RefSelectorActionList
        {...props}
        filterText={filterText}
        onFilterChange={setFilterText}
        refType={refType}
        onRefTypeChange={changeRefType}
        refsState={refsState}
        inputRef={inputRef}
        onSelectItem={onSelectItem}
        closeRefSelector={closeRefSelector}
        selectedRefType={normalizedSelectedRefType ?? refType}
        descriptionId={descriptionId}
        controlledPanelsEnabled={controlledPanelsEnabled}
      />
    </RefSelectorAnchoredOverlay>
  );
}

interface RefSelectorActionListProps extends RefSelectorProps {
  filterText: string;
  onFilterChange: (filterText: string) => void;
  onRefTypeChange: (refType: RefType) => void;
  refType: RefType;
  refsState: RefsState;
  selectedRefType: RefType;
  closeRefSelector: () => void;
  inputRef?: React.RefObject<HTMLInputElement | null>;
  descriptionId: string;
  controlledPanelsEnabled: boolean;
}

function RefSelectorActionList({
  currentCommitish,
  defaultBranch,
  filterText,
  getHref,
  hideShowAll,
  onSelectItem,
  closeOnSelect = true,
  closeRefSelector,
  onFilterChange,
  onRefTypeChange,
  selectedRefType,
  refsState,
  refType,
  types,
  inputRef,
  customFooterItemProps,
  viewAllJustify,
  actionListHeadingText,
  actionListDescription,
  descriptionId,
  controlledPanelsEnabled,
  branchesHref,
  tagsHref,
}: RefSelectorActionListProps) {
  const { refs: displayRefs } = refsState;
  const currentRepo = use(RepoCtx);
  const viewAllHref = refType === 'branch' ? (branchesHref ?? (currentRepo ? branchesPath(currentRepo.loc) : undefined)) : (tagsHref ?? (currentRepo ? refsPath(currentRepo.loc) : undefined));
  const showViewAll = !hideShowAll && viewAllHref !== undefined;

  function onFooterItemClick() {
    customFooterItemProps?.onClick?.();
    closeRefSelector();
  }

  // For screen reader users
  useEffect(() => {
    const refLabels = {
      branch: { single: 'branch', plural: 'branches' },
      tag: { single: 'tag', plural: 'tags' },
    } as const;
    const { single, plural } = refLabels[refType];
    const results = `${displayRefs.length} ${displayRefs.length === 1 ? single : plural} found`;
    // One second delay so that the results are announced after the user stops typing
    const timeoutID = setTimeout(() => {
      announce(results);
    }, 1000);
    return () => clearTimeout(timeoutID);
  }, [displayRefs, refType]);

  const refResults =
    displayRefs.length === 0 ? (
      <RefsZeroState />
    ) : (
      <RefsList
        ariaControls={refType === 'branch' ? 'branches' : 'tags'}
        filterText={filterText}
        refs={displayRefs}
        defaultBranch={refType === 'branch' ? defaultBranch : ''}
        currentCommitish={refType === selectedRefType ? currentCommitish : ''}
        getHref={getHref}
        onSelectItem={(ref) => {
          onSelectItem?.(ref, refType);
          if (closeOnSelect) closeRefSelector();
        }}
      />
    );

  return (
    <div className="py-2" style={{ display: 'flex', flexDirection: 'column', height: '100%' }}>
      <div className={styles.RefSelectorContainer}>
        <div className={styles.RefSelectorInnerContainer}>
          <h2 className={clsx('text-bold', styles.RefSelectorHeading)}>{actionListHeadingText ?? switchRefText(types ?? defaultTypes)}</h2>
          <IconButton tooltipDirection="w" aria-label="Cancel" variant="invisible" icon={XIcon} onClick={closeRefSelector} className={styles.RefSelectorCloseButton} />
        </div>

        {actionListDescription && (
          <p id={descriptionId} className="color-fg-muted f5" style={{ paddingLeft: '16px', paddingRight: '16px', paddingBottom: '8px' }}>
            {actionListDescription}
          </p>
        )}

        <RefTextFilter defaultText={filterText} refType={refType} onFilterChange={onFilterChange} ref={inputRef} />
      </div>
      <div style={{ paddingBottom: 2, flex: 1, minHeight: 0 }}>
        {(types ?? defaultTypes).length <= 1 ? (
          refResults
        ) : controlledPanelsEnabled ? (
          <RefTypePanels refType={refType} onRefTypeChanged={onRefTypeChange}>
            {refResults}
          </RefTypePanels>
        ) : (
          <>
            <div className="px-2 pb-2">
              <RefTypeTabs refType={refType} onRefTypeChanged={onRefTypeChange} className={styles.RefTypeTabs} />
            </div>
            {refResults}
          </>
        )}
      </div>
      <ActionList className="p-0">
        {(showViewAll || customFooterItemProps) && <ActionList.Divider className={clsx('d-block mt-0', styles.Divider)} />}

        {showViewAll && <ViewAllRefsAction justify={viewAllJustify} refType={refType} href={viewAllHref} onClick={closeRefSelector} />}

        {customFooterItemProps && <RefSelectorFooter {...customFooterItemProps} onClick={onFooterItemClick} />}
      </ActionList>
    </div>
  );
}

interface RefTextFilterProps {
  refType: RefType;
  onFilterChange: (filterText: string) => void;
  defaultText: string;
  ref?: React.Ref<HTMLInputElement>;
}

function RefTextFilter({ refType, onFilterChange, defaultText, ref }: RefTextFilterProps) {
  const [localText, setLocalText] = useState(defaultText);
  const [previousDefaultText, setPreviousDefaultText] = useState(defaultText);
  // Sync from parent when controlled value changes (e.g., cleared externally)
  if (defaultText !== previousDefaultText) {
    setLocalText(defaultText);
    setPreviousDefaultText(defaultText);
  }

  const placeholder = refType === 'tag' ? 'Search' : 'Find a branch...';
  const ariaLabel = refType === 'tag' ? 'Filter tags' : 'Filter branches';
  return (
    <div className={styles.RefSelectorFilterContainer}>
      <TextInput
        aria-label={ariaLabel}
        leadingVisual={SearchIcon}
        value={localText}
        placeholder={placeholder}
        ref={ref}
        onChange={(e) => {
          const target = e.target;
          setLocalText(target.value);
          startTransition(() => {
            onFilterChange(target.value);
          });
        }}
        className={styles.RefSelectorInput}
      />
    </div>
  );
}

function switchRefText(types: RefType[]) {
  if (types.includes('branch') && types.includes('tag')) {
    return 'Switch branches/tags';
  } else if (types.includes('branch')) {
    return 'Switch branches';
  } else if (types.includes('tag')) {
    return 'Switch tags';
  }
}

function RefsZeroState() {
  return <div className={styles.ZeroStateText}>Nothing to show</div>;
}

interface ViewAllRefsActionProps {
  refType: string;
  href: string;
  onClick?: () => void;
  justify?: RefSelectorProps['viewAllJustify'];
}

function ViewAllRefsAction({ refType, href, onClick, justify = 'start' }: ViewAllRefsActionProps) {
  const type = refType === 'branch' ? 'branches' : 'tags';
  return (
    <ActionList.LinkItem as={Link} to={href} role="link" onClick={onClick} className={styles.ViewAllRefsActionLink}>
      <div style={{ justifyContent: justify }} className={styles.ViewAllRefsActionText}>
        View all {type}
      </div>
    </ActionList.LinkItem>
  );
}
