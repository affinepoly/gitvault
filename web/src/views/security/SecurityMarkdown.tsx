/**
 * Markdown from the API (advisory descriptions, rule help, SECURITY.md) in the
 * legacy `markdown-body` style. react-markdown without raw HTML: embedded HTML
 * is dropped and link URLs go through react-markdown's default URL filter.
 */
import Markdown from 'react-markdown';
import remarkGfm from 'remark-gfm';

export function SecurityMarkdown({ source, className = '' }: { source: string; className?: string }) {
  return (
    <div className={`markdown-body ${className}`}>
      <Markdown remarkPlugins={[remarkGfm]} skipHtml>
        {source}
      </Markdown>
    </div>
  );
}
