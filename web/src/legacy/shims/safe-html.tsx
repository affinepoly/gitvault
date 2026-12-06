/**
 * Local stand-in for the legacy `safe-html` package. The app never injects
 * HTML (see README), so these components render the text content of the
 * markup instead of the markup itself.
 */
import type { HTMLAttributes } from 'react';

export type SafeHTMLString = string & { readonly __safeHTML?: true };

const textOf = (html: string): string =>
  typeof DOMParser === 'undefined'
    ? html.replace(/<[^>]*>/g, '')
    : (new DOMParser().parseFromString(html, 'text/html').body.textContent ?? '');

type Props = { html: SafeHTMLString } & Omit<HTMLAttributes<HTMLElement>, 'children'>;

export function UnsafeHTMLText({ html, ...rest }: Props) {
  return <span {...rest}>{textOf(html)}</span>;
}
export const VerifiedHTMLText = UnsafeHTMLText;
export function VerifiedHTMLDiv({ html, ...rest }: Props) {
  return <div {...rest}>{textOf(html)}</div>;
}
