/*
 * "Go to file" filter of the tree pane. Ported from the legacy frontend:
 * packages/code-view-shared/components/files-search/FileResultsList.tsx and FilesSearchBox.tsx
 * (+ FileResultsList.module.css, unchanged).
 * Changed: the file list comes from one `git/trees/{sha}?recursive=1` call (legacy `useTreeList`),
 * matching runs in-thread with a small subsequence matcher instead of the fzy.js web worker, and
 * the results always replace the tree inside the pane (the legacy narrow-screen mode; the
 * AnchoredOverlay used on large screens and the "See all results" code-search link are dropped).
 * The query lives in the pane (legacy FileQueryContext). `?search=1` (read from the hash route)
 * still autofocuses the box. Analytics and the `:line` suffix are dropped.
 */
import { FileDirectoryFillIcon, FileIcon, SearchIcon, XCircleFillIcon } from '@primer/octicons-react';
import { ActionList, Flash, FocusKeys, Spinner, TextInput, useFocusZone, useMergedRefs } from '@primer/react';
import { clsx } from 'clsx';
import React, { useCallback, useDeferredValue, useMemo } from 'react';
import { Link, useNavigate } from 'react-router-dom';

import styles from './FileResultsList.module.css';
import { filterPaths, matchPositions } from './find-file';

const LIST_SIZE = 40;

type FileResultsListProps = {
  /** Loads every file path of the current commit (called once, when the box is first used). */
  loadFiles: () => Promise<string[]>;
  /** Path shown in the main view, marked active in the results. */
  path: string;
  query: string;
  setQuery: (query: string) => void;
  getItemUrl(path: string): string;
  onItemSelected?: (path?: string) => void;
  searchBoxRef?: React.RefObject<HTMLInputElement | null>;
  className?: string;
};

export default function FileResultsList({ loadFiles, path, query, setQuery, getItemUrl, onItemSelected, searchBoxRef, className }: FileResultsListProps) {
  const internalInputRef = React.useRef<HTMLInputElement>(null);
  const inputRef = searchBoxRef ?? internalInputRef;
  // Start loading the paths before the user starts typing for a more responsive experience.
  const [preloadSearch, setPreloadSearch] = React.useState(query.length > 0);
  const { list, loading, error } = useTreeList(loadFiles, preloadSearch);
  const queryText = query.replaceAll(' ', '');
  const deferredQueryText = useDeferredValue(queryText);
  const matches = useMemo(() => (list && deferredQueryText ? filterPaths(list, deferredQueryText) : undefined), [list, deferredQueryText]);
  const navigate = useNavigate();
  const [focusedSearchIndex, setFocusedSearchIndex] = React.useState<number>(0);
  const [listFocusVisible, setListFocusVisible] = React.useState(() => isSearchUrl());

  const onRowClick = React.useCallback(
    (selectedPath: string) => {
      onItemSelected?.(selectedPath);
    },
    [onItemSelected],
  );

  const { containerRef: listRef } = useFocusZone(
    {
      bindKeys: FocusKeys.ArrowVertical | FocusKeys.HomeAndEnd,
      focusInStrategy: 'previous',
    },
    [loading, error],
  );

  const displayMatches = useMemo(() => matches?.slice(0, LIST_SIZE) ?? [], [matches]);
  const matchesTruncated = !!matches && matches.length > displayMatches.length;

  const handleSearchBoxKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    const { key, shiftKey, metaKey, altKey, ctrlKey } = event;
    if (shiftKey || metaKey || altKey) return;

    if (key === 'Escape') {
      if (query) {
        setQuery('');
      } else if (document.activeElement instanceof HTMLElement) {
        document.activeElement.blur();
      }
    } else if (!query) {
      return;
    } else if (key === 'Enter') {
      const selectedPath = displayMatches[focusedSearchIndex];
      if (selectedPath) {
        void navigate(getItemUrl(selectedPath));
        onItemSelected?.(selectedPath);
      }
    } else if (key === 'ArrowDown' || (ctrlKey && key === 'n')) {
      setFocusedSearchIndex((prev) => Math.min(prev + 1, displayMatches.length - 1));
      event.preventDefault();
    } else if (key === 'ArrowUp' || (ctrlKey && key === 'p')) {
      setFocusedSearchIndex((prev) => Math.max(prev - 1, 0));
      event.preventDefault();
    }
  };

  const listContents = (
    <div className={styles.Box}>
      {error ? (
        <Flash variant="danger" className="m-3">
          Failed to search
        </Flash>
      ) : (
        <ActionList ref={listRef as React.RefObject<HTMLUListElement | null>} className={styles.ActionList} role="listbox">
          {!loading &&
            displayMatches.map((match, index) => (
              <MemoizedFileResultRow
                active={match === path}
                index={index}
                key={match}
                focused={listFocusVisible && focusedSearchIndex === index}
                match={match}
                query={deferredQueryText}
                onClick={onRowClick}
                to={getItemUrl(match)}
                listRef={listRef}
              />
            ))}

          <div className="m-3 text-center">
            <FileResultsStatus loading={loading || !matches} visibleResultCount={displayMatches.length} truncated={matchesTruncated} />
          </div>
        </ActionList>
      )}
    </div>
  );

  return (
    <>
      <div className={className}>
        <FilesSearchBox
          ariaActiveDescendant={query && listFocusVisible && focusedSearchIndex > -1 ? `file-result-${focusedSearchIndex}` : undefined}
          ref={inputRef}
          query={query}
          onKeyDown={handleSearchBoxKeyDown}
          onPreload={() => setPreloadSearch(true)}
          onSearch={(newQuery) => {
            setQuery(newQuery);
            setFocusedSearchIndex(0);
          }}
          onBlur={(e) => {
            if (!listRef.current?.contains(e.relatedTarget)) {
              setListFocusVisible(false);
            }
          }}
          onFocus={() => setListFocusVisible(true)}
          className={styles.FilesSearchBox}
        />
      </div>
      {query && listContents}
    </>
  );
}

/** Legacy hooks/use-tree-list.ts, reduced to one lazy load of the file list. */
function useTreeList(loadFiles: () => Promise<string[]>, preload: boolean) {
  const [state, setState] = React.useState<{ list?: string[]; error: boolean }>({ error: false });
  React.useEffect(() => {
    if (!preload) return;
    let live = true;
    loadFiles().then(
      (list) => live && setState({ list, error: false }),
      () => live && setState({ error: true }),
    );
    return () => {
      live = false;
    };
  }, [loadFiles, preload]);
  return { list: state.list, loading: !state.list && !state.error, error: state.error };
}

/**
 * Whether the URL contains ?search=1 which indicates user is searching for a file
 * (legacy FilesSearchBox `isSearchUrl`; our routes live in the hash).
 */
export function isSearchUrl() {
  if (typeof window === 'undefined') return false;
  const hash = window.location.hash;
  const q = hash.indexOf('?');
  const params = new URLSearchParams(q >= 0 ? hash.slice(q + 1) : window.location.search);
  return params.get('search') === '1';
}

type SearchBoxProps = {
  ariaActiveDescendant?: string;
  onKeyDown?: React.KeyboardEventHandler<HTMLInputElement>;
  onPreload(): void;
  onSearch(query: string): void;
  onBlur?: React.FocusEventHandler<HTMLInputElement>;
  onFocus?: React.FocusEventHandler<HTMLInputElement>;
  query: string;
  className?: string;
  ref?: React.Ref<HTMLInputElement>;
};

/** Legacy FilesSearchBox.tsx (analytics dropped; the `t` hint is a static kbd). */
const FilesSearchBox = ({ ref, ariaActiveDescendant, onBlur, onFocus, onKeyDown, onPreload, onSearch, query, className }: SearchBoxProps) => {
  const inputRef = React.useRef<HTMLInputElement>(null);
  const mergedRef = useMergedRefs(ref ?? null, inputRef);

  const clearAction = query ? <TextInput.Action onClick={() => onSearch('')} icon={XCircleFillIcon} aria-label="Clear" className="fgColor-muted" /> : undefined;

  return (
    <TextInput
      // We want to focus the search box only if user navigates with ?search=1
      autoFocus={isSearchUrl()}
      ref={mergedRef}
      value={query}
      onKeyDown={onKeyDown}
      onChange={(e) => {
        onPreload();
        onSearch(e.target.value);
      }}
      className={clsx('d-flex', className)}
      aria-label="Go to file"
      aria-activedescendant={ariaActiveDescendant}
      autoCorrect="off"
      spellCheck="false"
      placeholder="Go to file"
      leadingVisual={SearchIcon}
      trailingAction={clearAction}
      trailingVisual={clearAction ? undefined : () => <kbd>t</kbd>}
      onFocus={(e) => {
        onPreload();
        e.target.select();
        onFocus?.(e);
      }}
      onBlur={onBlur}
    />
  );
};

interface FileResultStatusProps {
  visibleResultCount: number;
  truncated: boolean;
  loading: boolean;
}

function FileResultsStatus({ visibleResultCount, truncated, loading }: FileResultStatusProps) {
  const screenReaderOnly = !loading && !truncated && visibleResultCount !== 0;
  return (
    <span role="status" className={screenReaderOnly ? 'sr-only' : undefined} aria-label={loading ? 'Loading' : undefined}>
      {loading ? <Spinner size="large" /> : visibleResultCount === 0 ? 'No matches found' : truncated ? `First ${visibleResultCount} files shown.` : `Showing ${visibleResultCount} files.`}
    </span>
  );
}

interface FileResultRowProps {
  active: boolean;
  focused?: boolean;
  index: number;
  match: string;
  onClick?(path: string): void;
  query: string;
  to: string;
  isDirectory?: boolean;
  listRef?: React.RefObject<HTMLElement | null>;
}

const FileResultRow = ({ active, focused, index, match, query, to, isDirectory = false, onClick, listRef }: FileResultRowProps) => {
  const positionsList = matchPositions(query, match) ?? [];
  const ref = React.useRef<HTMLAnchorElement>(null);
  const leadingIcon = isDirectory ? DirectoryIcon : FileResultIcon;

  React.useEffect(() => {
    if (focused && ref.current && listRef?.current) {
      ref.current.scrollIntoView({ block: 'nearest', behavior: 'instant' });
    }
  }, [focused, listRef]);

  const onClickWrapped = useCallback(() => {
    onClick?.(match);
  }, [match, onClick]);

  return (
    <ActionList.Item role="group" active={active} className={clsx(focused ? styles.ActionList_ItemFocused : undefined)}>
      <Link
        to={to}
        ref={ref}
        role="option"
        onClick={onClickWrapped}
        id={`file-result-${index}`}
        tabIndex={0}
        data-focus-visible-added={focused || undefined}
        className={clsx('d-flex', styles.ActionList_Item)}
      >
        <div className="d-flex flex-1 flex-column overflow-hidden">
          <HighlightMatch text={match} positionsList={positionsList} LeadingIcon={leadingIcon} className={styles.HighlightMatch} />
        </div>
        {focused && <div className="sr-only">{`Go to ${isDirectory ? 'folder' : 'file'}`}</div>}
      </Link>
    </ActionList.Item>
  );
};

const DirectoryIcon = () => <FileDirectoryFillIcon aria-label="Directory" size="small" className={styles.Octicon} />;

const FileResultIcon = () => <FileIcon aria-label="File" className="fgColor-muted mr-2" size="small" />;

const MemoizedFileResultRow = React.memo(FileResultRow);

interface HighlightMatchProps {
  text: string;
  positionsList: number[];
  LeadingIcon?: React.ComponentType;
  className?: string;
}

function HighlightMatch({ text, positionsList, className, LeadingIcon }: HighlightMatchProps) {
  const parts: React.ReactNode[] = [];
  let lastPosition = 0;
  for (const i of positionsList) {
    if (Number(i) !== i || i < lastPosition || i > text.length) {
      continue;
    }
    const slice = text.slice(lastPosition, i);
    if (slice) {
      parts.push(allowSlashWrapping(slice));
    }

    lastPosition = i + 1;

    parts.push(
      <mark key={i} className="text-bold bgColor-transparent fgColor-default">
        {text[i]}
      </mark>,
    );
  }

  parts.push(allowSlashWrapping(text.slice(lastPosition)));

  return (
    <div className={className}>
      {LeadingIcon && <LeadingIcon />}
      {parts}
    </div>
  );
}

function allowSlashWrapping(text: string): string {
  // Add a zero-width-space after each slash, so that the browser can wrap the text
  return text.replaceAll('/', '/​');
}
