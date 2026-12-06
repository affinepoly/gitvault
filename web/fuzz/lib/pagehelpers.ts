/**
 * In-page helpers, installed with addInitScript on every document: `window.__fuzzCands(filter)`
 * lists visible, enabled interactive elements (only inside the top modal when one is open) and
 * `window.__fuzzName(el)` gives the accessible-ish name used in descriptors. Collection and
 * replay both go through these, so `nth` means the same thing in both.
 */
export function installPageHelpers(): void {
  const w = window as unknown as Record<string, unknown>;
  const CLICK =
    'a[href], button, [role=button], [role=menuitem], [role=menuitemradio], [role=menuitemcheckbox], [role=tab], [role=option], [role=checkbox], [role=switch], [role=radio], [role=treeitem], summary, select, input[type=checkbox], input[type=radio], label[for]';
  const FIELD =
    'input:not([type=hidden]):not([type=checkbox]):not([type=radio]):not([type=file]):not([type=submit]):not([type=button]):not([type=reset]):not([type=image]):not([type=color]):not([type=range]), textarea, [contenteditable="true"]';
  const visible = (el: Element) => {
    const b = el.getBoundingClientRect();
    if (b.width < 2 || b.height < 2) return false;
    const cs = getComputedStyle(el);
    return cs.visibility !== 'hidden' && cs.display !== 'none' && Number(cs.opacity) > 0.05;
  };
  const reactId = /^(_?r_|:r)[\w-]*:?_?$|^«r/;
  const text = (el: Element | null) => ((el as HTMLElement | null)?.innerText ?? el?.textContent ?? '').trim();
  const nameOf = (el: Element): string => {
    const h = el as HTMLInputElement;
    const lab = h.labels && h.labels.length ? text(h.labels[0] ?? null) : '';
    const lby = el.getAttribute('aria-labelledby');
    const lbyText = lby ? lby.split(/\s+/).map((id) => text(document.getElementById(id))).join(' ') : '';
    const isField = el.matches('input, textarea, select');
    const id = el.id && !reactId.test(el.id) ? el.id : '';
    return (el.getAttribute('aria-label') || lbyText || lab || (isField ? '' : text(el)) || el.getAttribute('placeholder') || el.getAttribute('name') || el.getAttribute('title') || id || '').replace(/\s+/g, ' ').slice(0, 80);
  };
  const modal = () => {
    const ms = Array.from(document.querySelectorAll('[role="dialog"][aria-modal="true"], dialog[open], [role="alertdialog"]')).filter(visible);
    return ms.length ? (ms[ms.length - 1] as Element) : null;
  };
  w.__fuzzName = nameOf;
  w.__fuzzCands = (filter: 'click' | 'field'): Element[] => {
    const root = modal() ?? document.body;
    if (!root) return [];
    return Array.from(root.querySelectorAll(filter === 'field' ? FIELD : CLICK)).filter((el) => {
      if (!visible(el)) return false;
      const h = el as HTMLElement & { disabled?: boolean; readOnly?: boolean };
      if (h.disabled || el.getAttribute('aria-disabled') === 'true' || h.readOnly) return false;
      return !el.closest('[inert]');
    });
  };
  w.__fuzzModal = () => modal() !== null;
}
