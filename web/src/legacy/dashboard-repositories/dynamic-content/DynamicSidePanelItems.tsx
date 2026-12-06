// Legacy source: packages/global-navigation/menu/dynamic-content/DynamicSidePanelItems.tsx and the
// `TopRepos` part of DynamicSidePanelContent.tsx (ported). The rendering is unchanged; the data hooks
// (`useInfiniteQuery` over Rails `/_side-panel-items/...`) are replaced by `useSidePanelItemsQuery` /
// `useSidePanelItemsSearch` below, fed by the REST `GET /user/repos`. Analytics are dropped.
import { ChevronUpIcon, SearchIcon } from '@primer/octicons-react';
import { ActionList, IconButton, NavList, Spinner, TextInput } from '@primer/react';
import { useCallback, useEffect, useMemo, useState } from 'react';

import { GitVaultAvatar } from '../../shims/avatar';
import { Link } from '../../shims/react-router';
import { useDebounce } from '../../shims/use-debounce';
import styles from './styles.module.css';

export const DEFAULT_ITEMS_PER_PAGE = 5;
export const DEFAULT_MAX_PAGES = 20;

export interface DynamicSidePanelItem {
  id: number;
  value: string;
  url: string;
  avatar_url: string;
  has_more?: boolean;
}

interface SidePanelItemsListProps {
  items: DynamicSidePanelItem[] | DynamicSidePanelItem[][];
}

function SidePanelItemsList({ items }: SidePanelItemsListProps) {
  return (
    <>
      {items.flat().map((item) => (
        <NavList.Item as={Link} key={item.value} to={item.url} data-testid="dynamic-side-panel-items-item">
          <NavList.LeadingVisual>
            <GitVaultAvatar size={16} src={item.avatar_url} />
          </NavList.LeadingVisual>
          {item.value}
        </NavList.Item>
      ))}
    </>
  );
}

/** Loads one page of items: `(page, perPage) => items`. */
export type SidePanelLoader = (page: number, perPage: number) => Promise<DynamicSidePanelItem[]>;
/** Searches items: `(term, limit) => items`. */
export type SidePanelSearcher = (term: string, limit: number) => Promise<DynamicSidePanelItem[]>;

interface UseSidePanelSearchProps {
  items: DynamicSidePanelItem[] | DynamicSidePanelItem[][];
  search?: SidePanelSearcher;
  itemsPerPage?: number;
}

function useSidePanelSearch({ items, search, itemsPerPage }: UseSidePanelSearchProps) {
  const [searchMode, setSearchMode] = useState(false);
  const [searchTerm, setSearchTerm] = useState('');
  const [debouncedSearchTerm, setDebouncedSearchTerm] = useState('');

  const DEBOUNCE_SPEED = 150;
  const debouncedSetSearchTerm = useDebounce((value: string) => setDebouncedSearchTerm(value), DEBOUNCE_SPEED);

  const activateSearch = useCallback(() => setSearchMode(true), []);
  const deactivateSearch = useCallback(() => {
    setSearchMode(false);
    setSearchTerm('');
    setDebouncedSearchTerm('');
  }, []);

  const handleSearchTermChange = useCallback(
    (e: React.ChangeEvent<HTMLInputElement>) => {
      const value = e.target.value;
      setSearchTerm(value); // Update immediately for UI responsiveness
      debouncedSetSearchTerm(value); // Update debounced term for querying
    },
    [debouncedSetSearchTerm],
  );

  const searchQuery = useSidePanelItemsSearch({ search, searchTerm: debouncedSearchTerm, itemsPerPage });

  // Determine which items to render: search results or original items
  const renderedItems = searchMode && debouncedSearchTerm && searchQuery.data ? searchQuery.data : items;
  return { searchMode, searchTerm, searchQuery, activateSearch, deactivateSearch, handleSearchTermChange, renderedItems };
}

export interface DynamicSidePanelProps {
  items: DynamicSidePanelItem[] | DynamicSidePanelItem[][];
  title: string;
  searchLabel?: string;
  search?: SidePanelSearcher;
  hasNextPage?: boolean;
  isLoading?: boolean;
  fetchNextPage?: () => void;
  itemsPerPage?: number;
}

export function DynamicSidePanelItems(props: DynamicSidePanelProps) {
  const { items, title, hasNextPage, itemsPerPage, isLoading, fetchNextPage, searchLabel, search } = props;
  const [showMoreClickCount, setShowMoreClickCount] = useState(0);

  const { searchMode, searchTerm, searchQuery, activateSearch, deactivateSearch, handleSearchTermChange, renderedItems } = useSidePanelSearch({
    items,
    search,
    itemsPerPage,
  });

  return (
    <>
      <NavList.Group>
        <NavList.GroupHeading as="h3" className={styles.groupHeading}>
          <div>{title}</div>
          {search && searchLabel && !searchMode ? (
            <IconButton size="small" variant="invisible" aria-label={searchLabel} icon={SearchIcon} data-testid="dynamic-side-panel-items-search-button" onClick={activateSearch} />
          ) : searchMode ? (
            <IconButton size="small" variant="invisible" aria-label="Close search" icon={ChevronUpIcon} data-testid="dynamic-side-panel-items-close-search-button" onClick={deactivateSearch} />
          ) : null}
        </NavList.GroupHeading>

        {searchMode && (
          <li tabIndex={-1} className={styles.searchInputWrapper}>
            <div className="d-flex width-full position-relative">
              <TextInput
                key="search-input"
                autoFocus
                aria-label={searchLabel}
                placeholder={searchLabel}
                value={searchTerm}
                onChange={handleSearchTermChange}
                leadingVisual={SearchIcon}
                className="mr-1 flex-auto"
                data-testid="dynamic-side-panel-items-search-input"
              />
              {searchQuery.isLoading && (
                <div className={styles.searchSpinner}>
                  <Spinner size="small" />
                </div>
              )}
            </div>
          </li>
        )}

        <SidePanelItemsList items={renderedItems} />

        {!isLoading && !searchMode && hasNextPage && fetchNextPage && (
          <ActionList.Item
            onSelect={() => {
              setShowMoreClickCount((prevCount) => prevCount + 1);
              fetchNextPage();
            }}
            data-testid="dynamic-side-panel-items-show-more"
          >
            <span className="color-fg-muted f6">{showMoreClickCount >= 2 ? 'Show even more' : 'Show more'}</span>
          </ActionList.Item>
        )}
      </NavList.Group>
      {isLoading && (
        <NavList.Group className="d-flex flex-justify-center width-full tmp-my-3">
          <Spinner data-testid="dynamic-side-panel-items-loader" size="small" />
        </NavList.Group>
      )}
    </>
  );
}

export interface DynamicMenuRepoItemProps {
  load: SidePanelLoader;
  search?: SidePanelSearcher;
  initialItems?: DynamicSidePanelItem[];
  itemsPerPage?: number;
  initialItemsPerPage?: number;
  maxPages?: number;
}

/**
 * Paged loading with the legacy rules: page 1 has `initialItemsPerPage` items, later pages
 * `itemsPerPage`; stop at `maxPages` or when a page comes back short.
 */
export function useSidePanelItemsQuery({ load, initialItems, itemsPerPage = DEFAULT_ITEMS_PER_PAGE, initialItemsPerPage, maxPages = DEFAULT_MAX_PAGES }: DynamicMenuRepoItemProps) {
  const [pages, setPages] = useState<DynamicSidePanelItem[][]>(initialItems ? [initialItems] : []);
  const [isLoading, setIsLoading] = useState(!initialItems);
  const [error, setError] = useState<unknown>(null);
  const [hasNextPage, setHasNextPage] = useState(true);

  const fetchPage = useCallback(
    async (pageParam: number, existing: DynamicSidePanelItem[][]) => {
      setIsLoading(true);
      try {
        // Page 1 is the short initial page; page n > 1 continues after it.
        const first = initialItemsPerPage ?? itemsPerPage;
        const items =
          pageParam === 1
            ? await load(1, first)
            : (await load(1, first + (pageParam - 1) * itemsPerPage)).slice(first + (pageParam - 2) * itemsPerPage);
        const perPage = pageParam === 1 ? first : itemsPerPage;
        setPages([...existing, items]);
        setHasNextPage(!(maxPages && pageParam >= maxPages) && items.length >= perPage);
      } catch (e) {
        setError(e);
      } finally {
        setIsLoading(false);
      }
    },
    [load, itemsPerPage, initialItemsPerPage, maxPages],
  );

  useEffect(() => {
    if (!initialItems) void fetchPage(1, []);
  }, [fetchPage, initialItems]);

  const fetchNextPage = useCallback(() => void fetchPage(pages.length + 1, pages), [fetchPage, pages]);
  return { data: { pages }, isLoading, error, hasNextPage, fetchNextPage };
}

export function useSidePanelItemsSearch({ search, searchTerm, itemsPerPage = DEFAULT_ITEMS_PER_PAGE }: { search?: SidePanelSearcher; searchTerm: string; itemsPerPage?: number }) {
  const [data, setData] = useState<DynamicSidePanelItem[] | undefined>(undefined);
  const [isLoading, setIsLoading] = useState(false);
  useEffect(() => {
    if (!search || !searchTerm.trim()) {
      setData(undefined);
      return;
    }
    let live = true;
    setIsLoading(true);
    search(searchTerm.trim(), itemsPerPage).then(
      (items) => live && setData(items),
      () => live && setData([]),
    ).finally(() => live && setIsLoading(false));
    return () => {
      live = false;
    };
  }, [search, searchTerm, itemsPerPage]);
  return useMemo(() => ({ data, isLoading }), [data, isLoading]);
}

export function TopRepos(props: DynamicMenuRepoItemProps) {
  const { fetchNextPage, hasNextPage, isLoading, data, error } = useSidePanelItemsQuery(props);
  if (error) return null;
  return (
    <DynamicSidePanelItems
      title="Top repositories"
      items={data.pages}
      searchLabel="Search for repositories"
      itemsPerPage={props.itemsPerPage}
      search={props.search}
      isLoading={isLoading}
      hasNextPage={hasNextPage}
      fetchNextPage={fetchNextPage}
    />
  );
}
