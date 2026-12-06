/*
 * README box after the legacy overview (packages/code-view-shared/components/directory/
 * DirectoryRichtextContent.tsx and the overview README tab bar): bordered box, a tab bar with
 * the book icon and file name, an outline/edit area on the right, `markdown-body` content.
 * Changed: the legacy app received rendered HTML from the server; here the Markdown is rendered
 * in the browser with react-markdown + remark-gfm (no raw HTML, so no sanitising step is needed).
 */
import { BookIcon, PencilIcon } from '@primer/octicons-react';
import { IconButton } from '@primer/react';
import { useMemo } from 'react';
import Markdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { Link } from 'react-router-dom';

import { blobPath, treePath, type RepoLoc } from '../app/paths';
import { isMarkdown } from './data';
import styles from './Readme.module.css';

export function ReadmeBox({ loc, refName, dir, name, text }: { loc: RepoLoc; refName: string; dir: string; name: string; text: string }) {
  const filePath = dir ? `${dir}/${name}` : name;
  return (
    <section className={styles.Box} aria-labelledby="readme-tab">
      <div className={styles.Header}>
        <nav aria-label="Repository files" className={styles.Tabs}>
          <Link id="readme-tab" to={blobPath(loc, refName, filePath)} aria-current="page" className={styles.Tab}>
            <BookIcon />
            {/^readme/i.test(name) ? 'README' : name}
          </Link>
        </nav>
        <div className={styles.Actions}>
          <IconButton icon={PencilIcon} variant="invisible" size="small" aria-label="Editing is not available yet" disabled />
        </div>
      </div>
      <div className={styles.Body}>
        <RenderedFile loc={loc} refName={refName} dir={dir} name={name} text={text} />
      </div>
    </section>
  );
}

/** Markdown as `markdown-body`; other text as preformatted text. */
export function RenderedFile({ loc, refName, dir, name, text }: { loc: RepoLoc; refName: string; dir: string; name: string; text: string }) {
  const components = useMemo<Components>(() => markdownComponents(loc, refName, dir), [loc, refName, dir]);
  if (!isMarkdown(name)) {
    return (
      <article className="markdown-body entry-content container-lg">
        <pre className={styles.Plain}>{text}</pre>
      </article>
    );
  }
  return (
    <article className="markdown-body entry-content container-lg" itemProp="text">
      <Markdown remarkPlugins={[remarkGfm]} components={components}>
        {text}
      </Markdown>
    </article>
  );
}

const isExternal = (href: string) => /^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith('//');

/** Resolve `a/b/../c` style paths against the README's directory. */
function resolvePath(dir: string, rel: string): string {
  const out = rel.startsWith('/') ? [] : dir.split('/').filter(Boolean);
  for (const part of rel.split('/')) {
    if (!part || part === '.') continue;
    if (part === '..') out.pop();
    else out.push(part);
  }
  return out.join('/');
}

function markdownComponents(loc: RepoLoc, refName: string, dir: string): Components {
  return {
    a({ href = '', children, node: _node, ...rest }) {
      if (!href || href.startsWith('#') || isExternal(href)) {
        return (
          <a href={href} {...rest} rel={isExternal(href) ? 'nofollow noopener noreferrer' : undefined}>
            {children}
          </a>
        );
      }
      const [p = '', hash] = href.split('#', 2);
      let decoded = p;
      try {
        decoded = decodeURIComponent(p);
      } catch {
        /* malformed percent-encoding (`%zz`): use the link as written instead of throwing */
      }
      const target = resolvePath(dir, decoded);
      const to = p.endsWith('/') ? treePath(loc, refName, target) : blobPath(loc, refName, target);
      return (
        <Link to={hash ? `${to}#${hash}` : to} {...rest}>
          {children}
        </Link>
      );
    },
    // Relative images would need the raw file host, which the backend does not serve yet.
    img({ src, alt, node: _node, ...rest }) {
      if (typeof src === 'string' && (isExternal(src) || src.startsWith('data:'))) return <img src={src} alt={alt ?? ''} {...rest} />;
      return <span className="fgColor-muted">[image: {alt || String(src ?? '')}]</span>;
    },
  };
}
