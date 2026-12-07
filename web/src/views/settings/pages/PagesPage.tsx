/**
 * GitVault Pages settings, from /work/decoded/app/views/edit_repositories/pages/pages.html.erb and
 * pages/build/_build_and_deployment.html.erb with the components they render
 * (app/components/pages/): DeploymentStatusComponent ("Your site is live at", Visit site, the
 * kebab menu with "Unpublish site"), BuildTypes::SelectComponent (Source: GitVault Actions /
 * Deploy from a branch), JekyllConfigComponent (Branch: branch and folder pickers, Save),
 * CustomDomainComponent and HttpsComponent (Enforce HTTPS).
 *
 * Changes: Primer React ActionMenu replaces the Primer ViewComponent ActionMenu/SelectPanel;
 * suggested workflow cards, the private-visibility selector, DNS check states and certificate
 * status are not shown (no REST data); writes go through REST POST/PUT/DELETE /pages. A server
 * without Pages answers GET /pages with 404 like a repository without a site, so the page shows
 * the "currently disabled" state and reports "not available" only when a write is refused.
 */
import { CheckIcon, FileDirectoryFillIcon, GitBranchIcon, KebabHorizontalIcon, LinkExternalIcon, TriangleDownIcon } from '@primer/octicons-react';
import { ActionList, ActionMenu, Banner, Button, Flash, IconButton, Link as PrimerLink, LinkButton, TextInput } from '@primer/react';
import { RelativeTime } from '../../../components/RelativeTime';
import { useState } from 'react';

import { useApi } from '../../../app/ApiContext';
import { ApiError } from '../../../api';
import {
  createPagesSite,
  deletePagesSite,
  latestPagesBuild,
  pagesSite,
  updatePagesSite,
  type PagesBuild,
  type PagesBuildType,
  type PagesSite,
} from '../../../api/settings/pages';
import { useCurrentRepo } from '../../../repos/RepoContext';
import { repoPath } from '../../../app/paths';
import { SettingsAsync, Subhead, isNotServed, useSettingsData } from '../components';
import { HELP, errorMessage } from '../actions/shared';
import s from './pages.module.css';

const BUILD_TYPES: { value: PagesBuildType; label: string; description: string }[] = [
  { value: 'workflow', label: 'GitVault Actions', description: 'Best for using frameworks and customizing your build process' },
  { value: 'legacy', label: 'Deploy from a branch', description: 'Classic Pages experience' },
];

interface Data {
  site: PagesSite | null;
  build: PagesBuild | null;
  branches: string[];
}

export function PagesPage() {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [reload, setReload] = useState(0);
  const state = useSettingsData(async (): Promise<Data> => {
    const site = await pagesSite(api, loc).catch((e: unknown) => {
      if (e instanceof ApiError && e.status === 404) return null;
      throw e;
    });
    const [build, branches] = await Promise.all([
      site ? latestPagesBuild(api, loc).catch(() => null) : Promise.resolve(null),
      api
        .branches(loc)
        .then((b) => b.map((x) => x.name))
        .catch(() => [] as string[]),
    ]);
    return { site, build, branches };
  }, [api, loc, reload]);

  return (
    <>
      <Subhead>GitVault Pages</Subhead>
      <p>
        <PrimerLink inline href="https://pages.gitvault.com">
          GitVault Pages
        </PrimerLink>{' '}
        is designed to host your personal, organization, or project pages from a GitVault repository.
      </p>
      <SettingsAsync state={state} label="Loading Pages settings…">
        {(data) => <PagesSettings data={data} onChange={() => setReload((n) => n + 1)} />}
      </SettingsAsync>
    </>
  );
}

function PagesSettings({ data, onChange }: { data: Data; onChange: () => void }) {
  const { api } = useApi();
  const { loc, repo } = useCurrentRepo();
  const { site, build } = data;
  const archived = !!repo.archived;
  const buildType: PagesBuildType = site?.build_type ?? 'legacy';
  const [error, setError] = useState<string | null>(null);
  const [unavailable, setUnavailable] = useState(false);

  /** Run a write; a refused write on a server without Pages shows the not-available banner. */
  const write = async (fn: () => Promise<unknown>, fallback: string): Promise<boolean> => {
    setError(null);
    try {
      await fn();
      onChange();
      return true;
    } catch (e) {
      if (isNotServed(e)) setUnavailable(true);
      else setError(errorMessage(e, fallback));
      return false;
    }
  };

  const setBuildType = (t: PagesBuildType) => {
    if (t === buildType && site) return;
    void write(() => (site ? updatePagesSite(api, loc, { build_type: t }) : createPagesSite(api, loc, t === 'legacy' ? { build_type: t, source: { branch: repo.default_branch, path: '/' } } : { build_type: t })), 'The source could not be saved');
  };

  return (
    <>
      {archived && site ? (
        <Banner variant="warning" className="mb-3" title="Read-only" hideTitle description="The associated GitVault Pages site remains published but settings are read-only." />
      ) : null}
      {unavailable ? (
        <Flash variant="default" className="mb-3">
          This GitVault server does not publish Pages sites yet, so these settings cannot be saved.
        </Flash>
      ) : null}
      {error ? (
        <Flash variant="danger" className="mb-3">
          {error}
        </Flash>
      ) : null}

      {site && site.html_url && build && !archived ? (
        <div className={s.status}>
          <div className={s.statusText}>
            <span className="text-bold">
              Your site is live at{' '}
              <PrimerLink inline href={site.html_url}>
                {site.html_url}
              </PrimerLink>
            </span>
            {build.pusher ? (
              <span className="f6 color-fg-muted m-0">
                Last{' '}
                <PrimerLink inline href={`${repoPath(loc)}/actions`}>
                  deployed
                </PrimerLink>{' '}
                by{' '}
                <PrimerLink inline href={`/${encodeURIComponent(build.pusher.login)}`}>
                  {build.pusher.login}
                </PrimerLink>{' '}
                <RelativeTime date={new Date(build.created_at)} tense="past" />
              </span>
            ) : null}
          </div>
          <div className="d-flex flex-nowrap gap-2">
            <LinkButton href={site.html_url} target="_blank" rel="noreferrer" leadingVisual={LinkExternalIcon} className="flex-self-start">
              Visit site
            </LinkButton>
            <ActionMenu>
              <ActionMenu.Anchor>
                <IconButton icon={KebabHorizontalIcon} aria-label="Additional site options" />
              </ActionMenu.Anchor>
              <ActionMenu.Overlay align="end">
                <ActionList>
                  <ActionList.Item variant="danger" onSelect={() => void write(() => deletePagesSite(api, loc), 'The site could not be unpublished')}>
                    Unpublish site
                  </ActionList.Item>
                </ActionList>
              </ActionMenu.Overlay>
            </ActionMenu>
          </div>
        </div>
      ) : null}

      <h2 className="f2 text-normal mb-1 mt-3">Build and deployment</h2>
      <span className={s.sourceLabel} id="pages-source-label">
        Source
      </span>
      <div className="d-flex flex-items-center mt-1">
        <ActionMenu>
          <ActionMenu.Button size="small" trailingAction={TriangleDownIcon} disabled={archived} aria-labelledby="pages-source-label pages-source-value">
            <span id="pages-source-value">{archived ? 'Deploy from a branch' : BUILD_TYPES.find((b) => b.value === buildType)?.label}</span>
          </ActionMenu.Button>
          <ActionMenu.Overlay width="medium">
            <ActionList selectionVariant="single">
              {BUILD_TYPES.map((b) => (
                <ActionList.Item key={b.value} selected={b.value === buildType} onSelect={() => setBuildType(b.value)}>
                  {b.label}
                  <ActionList.Description variant="block">{b.description}</ActionList.Description>
                </ActionList.Item>
              ))}
            </ActionList>
          </ActionMenu.Overlay>
        </ActionMenu>
      </div>

      {buildType === 'legacy' ? (
        <div className="mt-3 mb-4">
          <JekyllConfig data={data} archived={archived} write={write} />
        </div>
      ) : (
        <div className="mt-3 mb-4">
          <p className="mt-3">
            Workflow details will appear here once your site has been deployed. <PrimerLink inline href={`${repoPath(loc)}/actions`}>View workflow runs.</PrimerLink>
          </p>
        </div>
      )}

      {site ? <CustomDomain site={site} archived={archived} write={write} /> : null}
    </>
  );
}

type Write = (fn: () => Promise<unknown>, fallback: string) => Promise<boolean>;

const FOLDERS: { value: '/' | '/docs'; label: string }[] = [
  { value: '/', label: '/ (root)' },
  { value: '/docs', label: '/docs' },
];

function JekyllConfig({ data, archived, write }: { data: Data; archived: boolean; write: Write }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const { site, branches } = data;
  const initialBranch = site?.source?.branch ?? null;
  const initialDir = site?.source?.path ?? '/';
  const [branch, setBranch] = useState<string | null>(initialBranch);
  const [dir, setDir] = useState<'/' | '/docs'>(initialDir);
  const [saved, setSaved] = useState(false);
  const changed = branch !== initialBranch || (branch !== null && dir !== initialDir);
  const subdir = site?.source?.path === '/docs';

  const save = async () => {
    setSaved(false);
    const ok = await write(() => {
      if (branch === null) return deletePagesSite(api, loc);
      if (!site) return createPagesSite(api, loc, { build_type: 'legacy', source: { branch, path: dir } });
      return updatePagesSite(api, loc, { source: { branch, path: dir } });
    }, 'The source could not be saved');
    setSaved(ok);
  };

  return (
    <>
      <strong>Branch</strong>
      <p>
        {!site ? (
          <>GitVault Pages is currently disabled. {branches.length ? 'Select a source below to enable GitVault Pages for this repository.' : 'You must first add content to your repository before you can publish a GitVault Pages site.'} </>
        ) : (
          <>
            Your GitVault Pages site is currently being built from {subdir ? <>the <code>/docs</code> folder in </> : null}the <code>{site.source?.branch}</code> branch.{' '}
          </>
        )}
        <PrimerLink inline href={`${HELP}/articles/configuring-a-publishing-source-for-gitvault-pages/`}>
          Learn more about configuring the publishing source for your site
        </PrimerLink>
        .
      </p>
      <div className="d-flex flex-wrap flex-items-center gap-2 mb-4">
        <ActionMenu>
          <ActionMenu.Button leadingVisual={GitBranchIcon} trailingAction={TriangleDownIcon} disabled={archived}>
            <span className="text-bold">{branch ?? 'None'}</span>
          </ActionMenu.Button>
          <ActionMenu.Overlay width="medium">
            <ActionList selectionVariant="single" aria-label="Select branch">
              <ActionList.Item selected={branch === null} onSelect={() => setBranch(null)}>
                None
              </ActionList.Item>
              {branches.map((b) => (
                <ActionList.Item key={b} selected={b === branch} onSelect={() => setBranch(b)}>
                  {b}
                </ActionList.Item>
              ))}
            </ActionList>
          </ActionMenu.Overlay>
        </ActionMenu>
        {branch !== null ? (
          <span className="ml-1">
            <ActionMenu>
              <ActionMenu.Button leadingVisual={FileDirectoryFillIcon} trailingAction={TriangleDownIcon} disabled={archived}>
                <span className="text-bold">{FOLDERS.find((f) => f.value === dir)?.label}</span>
              </ActionMenu.Button>
              <ActionMenu.Overlay>
                <ActionList selectionVariant="single" aria-label="Select folder">
                  {FOLDERS.map((f) => (
                    <ActionList.Item key={f.value} selected={f.value === dir} onSelect={() => setDir(f.value)}>
                      {f.label}
                    </ActionList.Item>
                  ))}
                </ActionList>
              </ActionMenu.Overlay>
            </ActionMenu>
          </span>
        ) : null}
        {archived ? null : (
          <Button className="ml-1" disabled={!changed} onClick={() => void save()}>
            Save
          </Button>
        )}
        {saved ? <CheckIcon className="fgColor-success" aria-label="Page source has been saved" /> : null}
      </div>
    </>
  );
}

function CustomDomain({ site, archived, write }: { site: PagesSite; archived: boolean; write: Write }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const [cname, setCname] = useState(site.cname ?? '');
  const host = site.html_url ? new URL(site.html_url).host : `${loc.owner}.pages.gitvault.dev`;
  const httpsRequired = !site.cname;

  return (
    <>
      <h3 className="f3 text-normal mt-4">Custom domain</h3>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void write(() => updatePagesSite(api, loc, { cname: cname.trim() || null }), 'The custom domain could not be saved');
        }}
      >
        <label htmlFor="pages-cname-field" className="sr-only">
          Custom domain
        </label>
        <p>
          Custom domains allow you to serve your site from a domain other than <code>{host}</code>.{' '}
          <PrimerLink inline href={`${HELP}/pages/configuring-custom-domain`}>
            Learn more about configuring custom domains
          </PrimerLink>
          .
        </p>
        <div className="d-flex flex-wrap flex-items-center gap-1">
          <div className="pr-1">
            <TextInput id="pages-cname-field" className={s.cname} value={cname} onChange={(e) => setCname(e.target.value)} disabled={archived} autoComplete="off" />
          </div>
          <Button type="submit" disabled={archived || cname.trim() === (site.cname ?? '')}>
            Save
          </Button>
          <Button
            variant="danger"
            disabled={!site.cname || archived}
            onClick={() => {
              setCname('');
              void write(() => updatePagesSite(api, loc, { cname: null }), 'The custom domain could not be removed');
            }}
          >
            Remove
          </Button>
        </div>
      </form>
      <hr className={s.rule} />
      <div className={`${s.check} my-0`}>
        <input
          type="checkbox"
          id="pages-https-redirect-feature"
          checked={httpsRequired || !!site.https_enforced}
          disabled={httpsRequired || archived}
          onChange={(e) => void write(() => updatePagesSite(api, loc, { https_enforced: e.target.checked }), 'HTTPS enforcement could not be saved')}
        />
        <label htmlFor="pages-https-redirect-feature">
          Enforce HTTPS{' '}
          {httpsRequired ? (
            <span className={s.inlineNote}>
              — Required for your site because you are using the default domain (<code>{host}</code>)
            </span>
          ) : null}
        </label>
        <p className={s.note}>
          HTTPS provides a layer of encryption that prevents others from snooping on or tampering with traffic to your site.
          <br />
          When HTTPS is enforced, your site will only be served over HTTPS.{' '}
          <PrimerLink inline href={`${HELP}/pages/getting-started-with-gitvault-pages/securing-your-gitvault-pages-site-with-https`}>
            Learn more about securing your GitVault Pages site with HTTPS
          </PrimerLink>
          .
        </p>
      </div>
    </>
  );
}
