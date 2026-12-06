/*
 * Imported from the legacy frontend: packages/ref-selector/RefSelector.tsx
 * (+ RefSelector.module.css, unchanged). Changes: the props keep the interface of our interim
 * selector (refs come in as `RepoRefs`, `getHref` returns a router path) instead of
 * `owner`/`repo`/`cacheKey` for the Rails refs endpoint; `canCreateTag`, `onBeforeCreate`
 * (tag creation), `hotKey` and
 * `uiCommandId` (no hotkey/command system) are dropped; `branchesHref`/`tagsHref` are added for
 * the "View all" footer. `LoadingFailed` (Flash) is dropped: refs arrive already loaded.
 * The component body lives in RefSelectorV1.tsx, as in the legacy package.
 */
import { type AnchoredOverlayProps, Button, type ButtonProps } from '@primer/react';
import { TabNav } from '@primer/react/deprecated';
import { UnderlinePanels } from '@primer/react/experimental';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';

import type { RepoRefs } from '../../repos/use-refs';
import styles from './RefSelector.module.css';
import { RefSelectorV1 } from './RefSelectorV1';

export interface RefSelectorFooterProps {
  text: string;
  onClick?: () => void;
  /** Router path. */
  href?: string;
  className?: string;
}

export interface RefSelectorProps {
  /** The current ref or commit being viewed. */
  currentCommitish: string;
  /** The default branch for the current repository. */
  defaultBranch: string;
  /** Branches and tags of the repository. */
  refs: RepoRefs;
  /**
   * The type of the selected ref: 'branch' or 'tag'.
   * If 'tree', the ref selector will normalize to 'branch' and the display text will be the short SHA of the currentCommitish.
   */
  selectedRefType?: RefType | 'tree';
  /** Router path to open for a ref. */
  getHref: (ref: string) => string;
  /**
   * Offer "Create branch {filter} from {current}" when the filter matches no branch (legacy
   * `canCreate`, the viewer's push permission). Creates the branch with `POST …/git/refs` in the
   * current repository and opens `getHref(name)`.
   */
  canCreate?: boolean;
  /** Called with the server's message when branch creation fails (default: shown in the picker; legacy: a toast). */
  onCreateError?: (message: string) => void;
  /** Size of the button to render. */
  size?: ButtonProps['size'];
  /** A className to pass to the button that opens the ref selector. */
  buttonClassName?: string;
  /** The ending to put on the id of the ref selector button. */
  idEnding?: string;

  /** Router path of the "View all branches" footer link. Defaults to the current repository's branches page. */
  branchesHref?: string;
  /** Router path of the "View all tags" footer link. Defaults to the current repository's refs page. */
  tagsHref?: string;
  /** The aria-describedby attribute for the button that opens the ref selector. */
  ariaDescribedBy?: string;
  /** The aria-labelledby attribute for the button that opens the ref selector. */
  ariaLabelledBy?: string;
  /** The aria-label attribute for the button that opens the ref selector. */
  ariaLabel?: string;
  /**
   * The text to display on the button that opens the ref selector. If not provided,
   * this will be determined based on the `currentCommitish` prop.
   */
  buttonText?: string;
  /**
   * If false, button will prioritize text based on the `currentCommitish` prop even if buttonText is provided.
   * @default true
   */
  persistButtonText?: boolean;
  /** The prefix to display before the button text. */
  buttonPrefix?: string;
  /**
   * If true, the button will show an icon before the text.
   * @default true
   */
  showIcon?: boolean;
  /** If true, the ref selector will not show the "View all branches" option at the bottom. */
  hideShowAll?: boolean;
  /** The types of refs that the ref selector should display. By default, ['branch', 'tag'] */
  types?: RefType[];
  /** Optional callback that will be invoked when a ref item is clicked (mouse) or selected (keyboard). */
  onSelectItem?: (ref: string, refType: RefType) => void;
  /**
   * If true, when a ref item is selected, the ref selector is closed.
   * @default true (legacy: false, but it reloaded the page on navigation)
   */
  closeOnSelect?: boolean;
  /** A callback that is invoked on ref selector menu state change. */
  onOpenChange?: (open: boolean) => void;
  /** A callback that is invoked when the Branches / Tags tab changes. */
  onRefTypeChanged?: (refType: RefType) => void;
  /** Props for rendering a managed Action List/Link Item footer */
  customFooterItemProps?: RefSelectorFooterProps;
  /** Variant of the button to render. */
  variant?: ButtonProps['variant'];
  /** Optional alignment prop for the view all ref item */
  viewAllJustify?: 'center' | 'start';
  /** Optional prop to allow branch name to be > 125px */
  allowResizing?: boolean;
  /**
   * Use a focus zone (arrow keys and Tab) in the overlay.
   * @default true (as the legacy code view's ReposHeaderRefSelector)
   */
  useFocusZone?: boolean;
  /** Optional heading text for the action list. */
  actionListHeadingText?: string;
  /** Optional description text below the heading in the action list. */
  actionListDescription?: string;
  /** Disable the ref selector anchor button. */
  disabled?: ButtonProps['disabled'];
  /** Props to pass to the AnchoredOverlay component that wraps the action list. */
  anchoredOverlayProps?: Pick<AnchoredOverlayProps, 'height' | 'variant'>;
  /** Render custom anchor element instead of the default button. */
  renderAnchor?: AnchoredOverlayProps['renderAnchor'];
}

export type RefType = 'branch' | 'tag';
export const defaultTypes: RefType[] = ['branch', 'tag'];

/** An action menu that allows the user to switch between branches or tags. */
export function RefSelector(props: RefSelectorProps) {
  return <RefSelectorV1 {...props} />;
}

interface RefTypePanelsProps {
  refType: RefType;
  onRefTypeChanged: (refType: RefType) => void;
  children: ReactNode;
}

export function RefTypePanels({ refType, onRefTypeChanged, children }: RefTypePanelsProps) {
  return (
    <UnderlinePanels
      aria-label="Ref type"
      value={refType}
      activationMode="manual"
      onChange={({ value }) => {
        if (value !== 'branch' && value !== 'tag') {
          throw new Error(`Unexpected ref type: ${value}`);
        }
        onRefTypeChanged(value);
      }}
      className={styles.RefSelectorPanels}
    >
      <UnderlinePanels.Tab value="branch">Branches</UnderlinePanels.Tab>
      <UnderlinePanels.Tab value="tag">Tags</UnderlinePanels.Tab>
      <UnderlinePanels.Panel value="branch">{refType === 'branch' ? children : null}</UnderlinePanels.Panel>
      <UnderlinePanels.Panel value="tag">{refType === 'tag' ? children : null}</UnderlinePanels.Panel>
    </UnderlinePanels>
  );
}

interface RefTypeTabsProps {
  refType: RefType;
  onRefTypeChanged: (refType: RefType) => void;
  className?: string;
}

export function RefTypeTabs({ refType, onRefTypeChanged, className }: RefTypeTabsProps) {
  return (
    <TabNav aria-label="Ref type" className={clsx(styles.RefSelectorTabs, className)}>
      <TabNav.Link
        as={Button}
        id="branch-button"
        aria-controls="branches"
        selected={refType === 'branch'}
        onClick={() => onRefTypeChanged('branch')}
        className={styles.RefSelectorTabLink}
      >
        Branches
      </TabNav.Link>
      <TabNav.Link as={Button} id="tag-button" aria-controls="tags" selected={refType === 'tag'} onClick={() => onRefTypeChanged('tag')} className={styles.RefSelectorTabLink}>
        Tags
      </TabNav.Link>
    </TabNav>
  );
}
