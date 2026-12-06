// @ts-check
// Tiny DOM builder. Children are text nodes, never parsed as HTML.
import { ApiError } from './api.js';

/** @typedef {Node|string|number|null|undefined|false} Child */

/**
 * @param {string} tag
 * @param {Record<string, unknown>} [attrs] `on*` functions become listeners; null/false skip.
 * @param {...Child} children
 * @returns {HTMLElement}
 */
export function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === null || v === undefined || v === false) continue;
    if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), /** @type {EventListener} */ (v));
    else if (v === true) el.setAttribute(k, '');
    else el.setAttribute(k, String(v));
  }
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    el.append(typeof c === 'object' ? c : String(c));
  }
  return el;
}

/** Replace an element's children. @param {Element} el @param {...Child} children */
export function mount(el, ...children) {
  el.replaceChildren(...children.filter((c) => c !== null && c !== undefined && c !== false).map((c) => (typeof c === 'object' ? c : String(c))));
}

/** @param {unknown} e */
export function errorBox(e) {
  const err = e instanceof ApiError ? e : null;
  return h('div', { class: 'error', role: 'alert' },
    h('strong', {}, err ? (err.status ? `Error ${err.status}: ` : 'Error: ') : 'Error: '),
    e instanceof Error ? e.message : String(e),
    err?.documentationUrl ? h('span', {}, ' (', h('a', { href: err.documentationUrl, rel: 'noreferrer' }, 'docs'), ')') : null);
}
