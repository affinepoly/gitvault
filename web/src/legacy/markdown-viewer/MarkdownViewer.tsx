/*
 * Stand-in for the legacy packages/markdown-viewer (NewMarkdownViewer) as used by
 * packages/commenting/components/issue-comment/IssueMarkdownViewer.tsx.
 *
 * Changed: the legacy viewer received server-rendered, sanitised HTML. The Rust backend has no
 * markdown endpoint, so the Markdown is rendered in the browser with react-markdown + remark-gfm
 * (raw HTML is not rendered, so no sanitising step is needed). Task-list checkboxes are read-only.
 * `#123` issue references and `@login` mentions are linked like the legacy server renderer did.
 */
import {Children, cloneElement, isValidElement, useMemo, type ReactNode} from 'react'
import Markdown, {type Components} from 'react-markdown'
import remarkGfm from 'remark-gfm'

import styles from './IssueMarkdownViewer.module.css'

export type MarkdownViewerProps = {
  markdown: string | null | undefined
  /** Builds the `href` of `#123` references (repository-relative). */
  issueHref?: (n: number) => string
  /** Builds the `href` of `@login` mentions. */
  userHref?: (login: string) => string
  className?: string
  emptyText?: string
}

const isExternal = (href: string) => /^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith('//')
const REFERENCE = /(^|[\s(])(#(\d+)|@([A-Za-z0-9](?:[A-Za-z0-9-]{0,38})(?:\[bot\])?))(?=$|[\s.,;:!?)])/g

/** Split plain text into strings and reference links. */
export function linkReferences(
  text: string,
  issueHref?: (n: number) => string,
  userHref?: (login: string) => string,
): ReactNode[] {
  const out: ReactNode[] = []
  let last = 0
  for (const m of text.matchAll(REFERENCE)) {
    const [, lead = '', token = '', num, login] = m
    const start = (m.index ?? 0) + lead.length
    const href = num && issueHref ? issueHref(Number(num)) : login && userHref ? userHref(login) : undefined
    if (!href) continue
    if (start > last) out.push(text.slice(last, start))
    out.push(
      <a key={start} href={href} className={login ? 'user-mention' : 'issue-link'}>
        {token}
      </a>,
    )
    last = start + token.length
  }
  if (last < text.length) out.push(text.slice(last))
  return out
}

function withReferences(children: ReactNode, issueHref?: (n: number) => string, userHref?: (login: string) => string): ReactNode {
  return Children.map(children, child => {
    if (typeof child === 'string') return linkReferences(child, issueHref, userHref)
    if (isValidElement<{children?: ReactNode}>(child) && child.type !== 'code' && child.type !== 'a' && child.props.children) {
      return cloneElement(child, undefined, withReferences(child.props.children, issueHref, userHref))
    }
    return child
  })
}

export function MarkdownViewer({markdown, issueHref, userHref, className, emptyText = 'No description provided.'}: MarkdownViewerProps) {
  const components = useMemo<Components>(() => {
    const wrap =
      (Tag: 'p' | 'li' | 'td' | 'th' | 'em' | 'strong') =>
      ({children, node: _node, ...rest}: {children?: ReactNode; node?: unknown}) => <Tag {...rest}>{withReferences(children, issueHref, userHref)}</Tag>
    return {
      a({href = '', children, node: _node, ...rest}) {
        const external = isExternal(href)
        return (
          <a href={href} {...rest} rel={external ? 'nofollow noopener noreferrer' : undefined}>
            {children}
          </a>
        )
      },
      img({src, alt, node: _node, ...rest}) {
        if (typeof src === 'string' && (isExternal(src) || src.startsWith('data:'))) return <img src={src} alt={alt ?? ''} {...rest} />
        return <span className="fgColor-muted">[image: {alt || String(src ?? '')}]</span>
      },
      p: wrap('p'),
      li: wrap('li'),
      td: wrap('td'),
      th: wrap('th'),
      em: wrap('em'),
      strong: wrap('strong'),
    }
  }, [issueHref, userHref])

  if (!markdown || !markdown.trim()) return <span className={styles.MarkdownViewerHelpText}>{emptyText}</span>
  return (
    <div className={`markdown-body ${className ?? ''}`} data-testid="markdown-body">
      <Markdown remarkPlugins={[remarkGfm]} components={components}>
        {markdown}
      </Markdown>
    </div>
  )
}
