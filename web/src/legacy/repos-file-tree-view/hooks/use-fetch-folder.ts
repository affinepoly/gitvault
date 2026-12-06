/*
 * Ported from the legacy frontend: packages/repos-file-tree-view/hooks/use-fetch-folder.ts.
 * Changed: the folder is fetched through a `fetchFolderItems` callback (our `git/trees/{sha}`
 * loader) instead of a content URL; client-only file insertion, simplified-path splitting and the
 * known-folders analytics dispatch are dropped. As in legacy, fetched items are also stored on
 * the TreeItem so a re-mounted row keeps them.
 */
import { useSafeTimeout } from '@primer/react';
import React from 'react';

import type { NormalizedTreePayload } from '../loaders/fetch-tree';
import type { DirectoryItem, TreeItem } from '../types';

export type FetchFolderItems = (item: DirectoryItem) => Promise<NormalizedTreePayload>;

type FetchFolderResult = [
  () => Promise<void>,
  (folderItems?: Array<TreeItem<DirectoryItem>>, newTotalCount?: number) => void,
  Array<TreeItem<DirectoryItem>>,
  boolean,
  boolean,
  () => void,
  number,
];

export default function useFetchFolder(directory: TreeItem<DirectoryItem>, fetchFolderItems: FetchFolderItems): FetchFolderResult {
  const [items, setItems] = React.useState<Array<TreeItem<DirectoryItem>>>(directory.items);
  const [totalCount, setTotalCount] = React.useState<number>(directory.data.totalCount || 0);
  const [loading, setLoading] = React.useState<boolean>(false);
  const [error, setError] = React.useState<boolean>(false);
  const { safeSetTimeout } = useSafeTimeout();

  React.useEffect(() => {
    setItems(directory.items);
  }, [directory.items]);

  React.useEffect(() => {
    if (directory.data.totalCount !== undefined) setTotalCount(directory.data.totalCount);
  }, [directory.data.totalCount]);

  const clearError = React.useCallback(() => {
    setError(false);
  }, []);

  const incrementallyShowItems = React.useCallback(
    (folderItems?: Array<TreeItem<DirectoryItem>>, newTotalCount?: number) => {
      const newItems = folderItems || [...items];
      setItems(newItems.slice(0, 100));
      safeSetTimeout(() => {
        setItems(newItems);
        if (newTotalCount !== undefined) {
          setTotalCount(newTotalCount);
        }
      }, 1);
    },
    [items, safeSetTimeout],
  );

  const fetchFolder = React.useCallback(async () => {
    setError(false);
    setLoading(true);
    try {
      const folderPayload = await fetchFolderItems(directory.data);
      const folderItems = folderPayload.tree.items.map(
        (payloadItem: DirectoryItem): TreeItem<DirectoryItem> => ({
          items: [],
          data: { ...payloadItem },
          autoExpand: payloadItem.contentType === 'directory' && folderPayload.tree.items.length === 1,
        }),
      );
      directory.items = folderItems;
      directory.data.totalCount = folderPayload.tree.totalCount;
      if (folderItems.length > 100) {
        incrementallyShowItems(folderItems, folderPayload.tree.totalCount);
      } else {
        setItems(folderItems);
        setTotalCount(folderPayload.tree.totalCount);
      }
    } catch {
      setError(true);
    }
    setLoading(false);
  }, [fetchFolderItems, directory, incrementallyShowItems]);

  return [fetchFolder, incrementallyShowItems, items, loading, error, clearError, totalCount];
}
