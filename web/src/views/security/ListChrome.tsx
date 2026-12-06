/**
 * Shared pieces of the alert list pages: the search bar (legacy `@gitvault-ui/filter`
 * `Filter` input; here a Primer TextInput that submits the raw query on Enter) and
 * page links from the `Link` header.
 */
import { SearchIcon } from '@primer/octicons-react';
import { Pagination, TextInput } from '@primer/react';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';

export function AlertFilterBar({ query, label, placeholder, toPath }: { query: string; label: string; placeholder: string; toPath: (q: string) => string }) {
  const navigate = useNavigate();
  const [value, setValue] = useState(query);
  return (
    <search aria-label={label} className="mb-3">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          navigate(toPath(value.trim()));
        }}
      >
        <TextInput key={query} block leadingVisual={SearchIcon} aria-label={label} placeholder={placeholder} value={value} onChange={(e) => setValue(e.target.value)} />
      </form>
    </search>
  );
}

export function AlertPagination({ page, last, toPath }: { page: number; last: number; toPath: (page: number) => string }) {
  if (last <= 1) return null;
  return (
    <div className="mt-3">
      <Pagination pageCount={last} currentPage={page} hrefBuilder={(p) => `#${toPath(p)}`} />
    </div>
  );
}

/** Last page number from the `Link` header links of a page. */
export const lastPage = (links: { last?: number; prev?: number; next?: number }, page: number): number => links.last ?? (links.next ? page + 1 : page);
