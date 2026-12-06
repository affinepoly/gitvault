// @ts-check
// Icons are static SVG files in src/icons/, drawn through a CSS mask (see style.css),
// so they follow the text colour. Nothing here comes from API data.
import { h } from './dom.js';

/** @typedef {'repo'|'lock'|'code'|'git-branch'|'tag'|'git-compare'|'git-commit'|'file'|'file-directory'|'file-submodule'|'shield'|'chevron-right'|'history'} IconName */

/**
 * Decorative icon (hidden from assistive tech). Pass a label to make it meaningful.
 * @param {IconName} name
 * @param {string} [label]
 */
export function icon(name, label) {
  return h('span', label
    ? { class: `icon icon-${name}`, role: 'img', 'aria-label': label }
    : { class: `icon icon-${name}`, 'aria-hidden': 'true' });
}
