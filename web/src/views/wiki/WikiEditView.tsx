/**
 * New and edit page (`#/{owner}/{repo}/wiki/_new[?name=]`, `/wiki/{page}/_edit`), after decoded
 * app/views/wiki/new.html.erb, edit.html.erb and editors/_gollum.html.erb: title field, the
 * Write / Preview `tabnav`, the "Edit mode" format select, "Page content" textarea, "Edit message"
 * and the "Save page" button; the edit header has Page history, New page and Delete page.
 * The first page of an empty wiki starts as Home with wiki/_default_home_body.erb.
 *
 * Changed: the Gollum toolbar and markup help (editors/_buttons, _help) and image upload are left
 * out; only Markdown can be written (the other `FORMAT_NAMES` are listed but disabled, since the
 * browser can only preview Markdown), except that a page keeps its own format. The edit-conflict
 * check sends the starting revision as `sha` and shows the legacy message on 409, instead of
 * polling `wiki/:id/_current` (modules/gitvault/wiki/wiki-edit.ts).
 */
import { BookIcon } from '@primer/octicons-react';
import { Button, Flash, Select, Textarea, TextInput, useConfirm } from '@primer/react';
import { useEffect, useId, useState, type FormEvent } from 'react';
import { Link as RouterLink, useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { clsx } from 'clsx';
import { ApiError } from '../../api';
import { useApi } from '../../app/ApiContext';
import { useAsync } from '../../components/common';
import { createWikiPage, deleteWikiPage, getWikiPage, updateWikiPage, WIKI_FORMATS, type WikiFormat, type WikiPage } from '../../api/wiki';
import { useCurrentRepo } from '../../repos/RepoContext';
import { TabAsync } from '../repo-tabs/Unavailable';
import { useDocumentTitle, useWikiBase, type WikiBase } from './WikiPageView';
import { WikiMarkdown } from './WikiMarkdown';
import { wikiNewPath, wikiPath } from './paths';
import styles from './Wiki.module.css';

const CONFLICT = 'Someone has edited the wiki since you started. Please reload this page and re-apply your changes.';

export function WikiNewView() {
  const base = useWikiBase();
  return (
    <TabAsync state={base} what="The wiki" icon={BookIcon}>
      {(b) => <Editor base={b} />}
    </TabAsync>
  );
}

export function WikiEditView() {
  const { page: slug = 'Home' } = useParams();
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const base = useWikiBase();
  const page = useAsync(() => getWikiPage(api, loc.owner, loc.repo, slug), [api, loc.owner, loc.repo, slug]);
  const both = base.status !== 'ok' ? base : page.status !== 'ok' ? page : { status: 'ok' as const, data: { base: base.data, page: page.data } };
  return (
    <TabAsync state={both} what="The wiki" icon={BookIcon}>
      {(d) => <Editor key={d.page.sha} base={d.base} page={d.page} />}
    </TabAsync>
  );
}

function Editor({ base, page }: { base: WikiBase; page?: WikiPage }) {
  const { api } = useApi();
  const { loc } = useCurrentRepo();
  const navigate = useNavigate();
  const confirm = useConfirm();
  const [params] = useSearchParams();
  const first = !page && base.pages.length === 0;
  const [title, setTitle] = useState(page?.title ?? params.get('name') ?? (first ? 'Home' : ''));
  const [format, setFormat] = useState<WikiFormat>(page?.format ?? 'markdown');
  const [content, setContent] = useState(page?.content ?? (first ? `Welcome to the ${loc.owner}/${loc.repo} wiki!` : ''));
  const [message, setMessage] = useState('');
  const [tab, setTab] = useState<'write' | 'preview'>('write');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dirty = page ? title !== page.title || content !== page.content || format !== page.format : title.trim() !== '' || content.trim() !== '';
  const ids = { title: useId(), body: useId(), format: useId(), message: useId() };
  useDocumentTitle(page ? `Editing ${page.title} · ${loc.owner}/${loc.repo} Wiki` : `Create new page · ${loc.owner}/${loc.repo} Wiki`);

  // `data-warn-unsaved-changes="Your changes will be lost."`
  useEffect(() => {
    if (!dirty || saving) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty, saving]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!title.trim() || !content.trim()) return;
    setSaving(true);
    setError(null);
    try {
      const input = { title: title.trim(), format, content, message: message.trim() || undefined };
      const saved = page
        ? await updateWikiPage(api, loc.owner, loc.repo, page.slug, { ...input, sha: page.sha })
        : await createWikiPage(api, loc.owner, loc.repo, input);
      navigate(wikiPath(loc, saved.slug));
    } catch (err) {
      setSaving(false);
      setError(err instanceof ApiError && err.status === 409 ? CONFLICT : err instanceof Error ? err.message : String(err));
    }
  };

  const remove = async () => {
    if (!page) return;
    const ok = await confirm({ title: 'Delete page', content: 'Are you sure you want to delete this page?', confirmButtonContent: 'Delete page', confirmButtonType: 'danger' });
    if (!ok) return;
    try {
      setSaving(true);
      await deleteWikiPage(api, loc.owner, loc.repo, page.slug);
      navigate(wikiPath(loc));
    } catch (err) {
      setSaving(false);
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <div className={styles.Wrapper} id="wiki-wrapper">
      <div className={styles.Header}>
        <h1 className={styles.Title}>{page ? `Editing ${page.title}` : 'Create new page'}</h1>
        {page ? (
          <div className={styles.Actions}>
            <Button as={RouterLink} to={wikiPath(loc, page.slug, '_history')} size="small">
              Page history
            </Button>
            <Button as={RouterLink} to={wikiNewPath(loc)} size="small" variant="primary">
              New page
            </Button>
            {page.slug.toLowerCase() !== 'home' ? (
              <Button size="small" variant="danger" onClick={() => void remove()} disabled={saving}>
                Delete page
              </Button>
            ) : null}
          </div>
        ) : null}
      </div>

      <div id="wiki-content">
        <form className={styles.Editor} onSubmit={(e) => void submit(e)} aria-label={page ? `Edit ${page.title}` : 'Create new page'}>
          <div className={styles.TitleField}>
            <label htmlFor={ids.title} className={styles.Label}>
              Title <span aria-hidden="true">*</span>
            </label>
            <TextInput id={ids.title} block required className={styles.TitleInput} value={title} onChange={(e) => setTitle(e.target.value)} />
          </div>

          <div className={styles.Tabnav} role="tablist">
            <button type="button" role="tab" aria-selected={tab === 'write'} className={clsx(styles.Tab, tab === 'write' && styles.TabSelected)} onClick={() => setTab('write')}>
              Write
            </button>
            <button type="button" role="tab" aria-selected={tab === 'preview'} className={clsx(styles.Tab, tab === 'preview' && styles.TabSelected)} onClick={() => setTab('preview')}>
              Preview
            </button>
          </div>

          <div className={styles.FunctionBar}>
            <div className={styles.FormatSelector}>
              <label htmlFor={ids.format}>Edit mode:</label>
              <Select id={ids.format} size="small" value={format} onChange={(e) => setFormat(e.target.value as WikiFormat)}>
                {WIKI_FORMATS.map(([f, name]) => (
                  <Select.Option key={f} value={f} disabled={f !== 'markdown' && f !== page?.format}>
                    {name}
                  </Select.Option>
                ))}
              </Select>
            </div>
          </div>

          {error ? (
            <Flash variant="danger" className="mb-2">
              {error}
            </Flash>
          ) : null}

          {tab === 'write' ? (
            <>
              <label htmlFor={ids.body} className={clsx(styles.Label, styles.BodyLabel)}>
                Page content <span aria-hidden="true">*</span>
              </label>
              <Textarea id={ids.body} block required resize="vertical" rows={18} className={styles.Body} value={content} onChange={(e) => setContent(e.target.value)} />
            </>
          ) : (
            <div className={styles.Preview} role="tabpanel">
              {content.trim() ? <WikiMarkdown loc={loc} format={format} content={content} /> : <p className="fgColor-muted">Nothing to preview</p>}
            </div>
          )}

          <div className={styles.Summary}>
            <label htmlFor={ids.message} className={styles.Label}>
              Edit message
            </label>
            <TextInput
              id={ids.message}
              block
              value={message}
              placeholder={page ? `Updated ${title || page.title} (${format})` : `Created ${title || 'page'} (${format})`}
              onChange={(e) => setMessage(e.target.value)}
            />
          </div>

          <div className={styles.FormActions}>
            <Button type="submit" variant="primary" disabled={saving || !title.trim() || !content.trim()} block={false}>
              {saving ? 'Saving…' : 'Save page'}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
