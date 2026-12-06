/**
 * Renders a wiki page body. Legacy `wiki_data(page, ...)` rendered the page server-side through
 * Gollum (any markup format) and returned sanitised HTML. There is no render endpoint here, so
 * Markdown is rendered in the browser with react-markdown + remark-gfm (raw HTML is not rendered,
 * so no sanitising step); other formats are shown as preformatted text. Gollum `[[links]]` are
 * rewritten first (src/api/wiki.ts `rewriteWikiLinks`), headings get the anchors the table of
 * contents links to.
 */
import { useMemo } from 'react';
import Markdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { AnchorSlugger, headingText, rewriteWikiLinks, type WikiFormat } from '../../api/wiki';
import type { RepoLoc } from '../../app/paths';
import { wikiHref } from './paths';
import styles from './Wiki.module.css';

const isExternal = (href: string) => /^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith('//');

function textOf(node: unknown): string {
  if (typeof node === 'string' || typeof node === 'number') return String(node);
  if (Array.isArray(node)) return node.map(textOf).join('');
  if (node && typeof node === 'object' && 'props' in node) return textOf((node as { props: { children?: unknown } }).props.children);
  return '';
}

export function WikiMarkdown({ loc, format, content, exists }: { loc: RepoLoc; format: WikiFormat; content: string; exists?: (slug: string) => boolean }) {
  const source = useMemo(
    () => (format === 'markdown' ? rewriteWikiLinks(content, (slug, anchor) => wikiHref(loc, slug, anchor), exists) : content),
    [content, exists, format, loc],
  );
  const components = useMemo<Components>(() => {
    // One slugger per render, so anchors match tocFromMarkdown (document order, `-1` suffixes).
    const slugger = new AnchorSlugger();
    const heading =
      (Tag: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6') =>
      ({ children, node: _node, ...rest }: { children?: React.ReactNode; node?: unknown }) => (
        <Tag {...rest} id={`wiki-${slugger.slug(headingText(textOf(children)))}`}>
          {children}
        </Tag>
      );
    return {
      h1: heading('h1'),
      h2: heading('h2'),
      h3: heading('h3'),
      h4: heading('h4'),
      h5: heading('h5'),
      h6: heading('h6'),
      a({ href = '', title, children, node: _node, ...rest }) {
        const external = isExternal(href) && !href.startsWith('#');
        return (
          <a {...rest} href={href} className={title === 'absent' ? styles.Absent : undefined} rel={external ? 'nofollow noopener noreferrer' : undefined}>
            {children}
          </a>
        );
      },
      img({ src, alt, node: _node, ...rest }) {
        if (typeof src === 'string' && (isExternal(src) || src.startsWith('data:'))) return <img src={src} alt={alt ?? ''} {...rest} />;
        // Relative images live in the wiki repository, which has no raw file endpoint yet.
        return <span className="fgColor-muted">[image: {alt || String(src ?? '')}]</span>;
      },
    };
    // `source` is a dependency so the slugger restarts for each new body.
  }, [source]);

  if (format !== 'markdown')
    return (
      <div className="markdown-body">
        <pre>{content}</pre>
      </div>
    );
  return (
    <div className="markdown-body">
      <Markdown remarkPlugins={[remarkGfm]} components={components}>
        {source}
      </Markdown>
    </div>
  );
}
