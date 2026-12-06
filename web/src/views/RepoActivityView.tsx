/*
 * Repository activity (`/{owner}/{repo}/activity`, the About sidebar's Activity link). Legacy
 * rendered it on the server (`repositories/activities`: a PageLayout with an "Activity" header
 * over a list of pushes, branch creations and deletions); there is no React source in the dump.
 * This keeps that frame, a header and a role="list" of events, rendered with the feed items of
 * the dashboard (same markup family). Data: `GET /repos/{o}/{r}/events?per_page=30&page=`.
 */
import { PulseIcon } from '@primer/octicons-react';
import { PageLayout, Pagination } from '@primer/react';
import { Blankslate } from '@primer/react/experimental';
import { useEffect } from 'react';
import { useSearchParams } from 'react-router-dom';

import type { GitVaultEvent } from '../api/activity';
import { parseLinks, qs, repoBase, request } from '../api/http';
import { useApi } from '../app/ApiContext';
import { repoPath } from '../app/paths';
import { Async, useAsync } from '../components/common';
import { useCurrentRepo } from '../repos/RepoContext';
import { FeedItem } from './dashboard/Feed';

export function RepoActivityView() {
  const { loc } = useCurrentRepo();
  const { api } = useApi();
  const [params] = useSearchParams();
  const page = Math.max(1, Number(params.get('page')) || 1);
  useEffect(() => {
    document.title = `Activity · ${loc.owner}/${loc.repo}`;
  }, [loc]);
  const state = useAsync(async () => {
    const { data, headers } = await request<GitVaultEvent[]>(api, 'GET', `${repoBase(loc.owner, loc.repo)}/events${qs({ per_page: 30, page })}`);
    return { events: data, links: parseLinks(headers.get('Link')) };
  }, [api, loc, page]);
  const base = `${repoPath(loc)}/activity`;
  return (
    <div className="container-xl px-3 px-md-4 px-lg-5 py-4">
      <PageLayout rowGap="none" padding="none" containerWidth="full">
        <PageLayout.Header divider="line" className="mb-3">
          <h1 className="f2 text-normal pb-2">Activity</h1>
        </PageLayout.Header>
        <PageLayout.Content as="div">
          <Async state={state} label="Loading activity…">
            {({ events, links }) =>
              events.length === 0 ? (
                <Blankslate border spacious>
                  <Blankslate.Visual>
                    <PulseIcon size="medium" />
                  </Blankslate.Visual>
                  <Blankslate.Heading>No activity yet</Blankslate.Heading>
                  <Blankslate.Description>Pushes, branch and tag changes, issues and pull requests in this repository appear here.</Blankslate.Description>
                </Blankslate>
              ) : (
                <>
                  <div role="list" aria-label="Repository activity">
                    {events.map((e) => (
                      <div role="listitem" key={e.id} className="border-bottom">
                        <FeedItem event={e} />
                      </div>
                    ))}
                  </div>
                  {links.next || page > 1 ? (
                    <Pagination
                      pageCount={links.last ?? (links.next ? page + 1 : page)}
                      currentPage={page}
                      hrefBuilder={(n) => (n > 1 ? `${base}?page=${n}` : base)}
                      showPages={false}
                    />
                  ) : null}
                </>
              )
            }
          </Async>
        </PageLayout.Content>
      </PageLayout>
    </div>
  );
}
