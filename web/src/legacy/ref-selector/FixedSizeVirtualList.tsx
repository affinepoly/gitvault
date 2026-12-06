/*
 * Imported from the legacy frontend: packages/ref-selector/FixedSizeVirtualList.tsx.
 * Changes: `@gitvault-ui/virtualizer` (a TanStack Virtual wrapper) is replaced by a small local
 * fixed-row-height virtualizer (`useFixedSizeVirtualizer`: scroll position / row height, with
 * overscan). Rendering is unchanged.
 */
import { ActionList } from '@primer/react';
import React, { useLayoutEffect, useRef, useState } from 'react';

export interface FixedSizeVirtualizedListProps<T> {
  items: T[];
  itemHeight: number;
  renderItem: (item: T, index: number) => React.ReactNode;
  makeKey: (item: T) => string;
  style?: React.CSSProperties; // style to apply to the list container
  ariaControls?: string;
  shouldUseActionList?: boolean; // determines if ActionList or ul is used to wrap list items
  className?: string;
  containerRole?: string;
}

interface VirtualItem {
  index: number;
  start: number;
  size: number;
}

const overscan = 5;

/** Visible rows of a list whose rows all have the same height, inside the scroll element `parentRef`. */
function useFixedSizeVirtualizer(count: number, itemHeight: number, parentRef: React.RefObject<HTMLElement | null>) {
  const [viewport, setViewport] = useState({ scrollTop: 0, height: 0 });

  useLayoutEffect(() => {
    const el = parentRef.current;
    if (!el) return;
    const update = () => setViewport({ scrollTop: el.scrollTop, height: el.clientHeight });
    update();
    el.addEventListener('scroll', update, { passive: true });
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(update);
    observer?.observe(el);
    return () => {
      el.removeEventListener('scroll', update);
      observer?.disconnect();
    };
  }, [parentRef]);

  const first = Math.max(0, Math.floor(viewport.scrollTop / itemHeight) - overscan);
  // Before the first measurement, render about one screen of rows.
  const visible = Math.ceil((viewport.height || 400) / itemHeight);
  const last = Math.min(count - 1, first + visible + 2 * overscan);
  const items: VirtualItem[] = [];
  for (let index = first; index <= last; index++) {
    items.push({ index, start: index * itemHeight, size: itemHeight });
  }
  return { items, totalSize: count * itemHeight };
}

export function FixedSizeVirtualList<T>({
  items,
  itemHeight,
  style,
  renderItem,
  makeKey,
  ariaControls,
  shouldUseActionList = false,
  className,
  containerRole = 'none',
}: FixedSizeVirtualizedListProps<T>) {
  const parentRef = useRef<HTMLDivElement>(null);

  const { items: rows, totalSize } = useFixedSizeVirtualizer(items.length, itemHeight, parentRef);

  return (
    <ListContainer ref={parentRef} style={style} totalSize={totalSize} id={ariaControls} shouldUseActionList={shouldUseActionList} className={className}>
      {rows.map((row, index) => {
        const item = items[row.index] as T;
        return (
          <ItemContainer containerRole={containerRole} key={makeKey(item)} row={row}>
            {renderItem(item, index)}
          </ItemContainer>
        );
      })}
    </ListContainer>
  );
}

function ListContainer({
  ref: forwardedRef,
  children,
  style,
  totalSize,
  id,
  shouldUseActionList,
  className,
}: React.PropsWithChildren<{
  totalSize: number;
  style?: React.CSSProperties;
  id?: string;
  shouldUseActionList?: boolean;
  className?: string;
  ref?: React.Ref<HTMLDivElement>;
}>) {
  return (
    <div ref={forwardedRef} style={style} className={className}>
      {shouldUseActionList ? (
        <ActionList id={id} role="menu" style={{ height: totalSize, width: '100%', position: 'relative' }} selectionVariant={'single'}>
          {children}
        </ActionList>
      ) : (
        <ul role="menu" style={{ height: totalSize, width: '100%', position: 'relative' }} id={id}>
          {children}
        </ul>
      )}
    </div>
  );
}

function ItemContainer({ children, containerRole = 'none', row }: React.PropsWithChildren<{ containerRole?: string; row: VirtualItem }>) {
  // Each row is absolutely positioned and moved with a CSS transform; these styles are all
  // required or the list virtualization will not position rows correctly.
  return (
    <li
      role={containerRole}
      style={{
        position: 'absolute',
        top: 0,
        left: 0,
        width: '100%',
        height: `${row.size}px`,
        transform: `translateY(${row.start}px)`,
      }}
    >
      {children}
    </li>
  );
}
