/**
 * Local equivalent of the legacy `aria-live` package. Legacy used `ariaNotify`
 * with a polyfill; here a shared visually hidden live region is used.
 */
let regions: { polite: HTMLElement; assertive: HTMLElement } | null = null;

function region(assertive: boolean): HTMLElement | null {
  if (typeof document === 'undefined') return null;
  if (!regions) {
    const make = (live: 'polite' | 'assertive') => {
      const el = document.createElement('div');
      el.className = 'sr-only';
      el.setAttribute('aria-live', live);
      el.setAttribute('aria-atomic', 'true');
      document.body.appendChild(el);
      return el;
    };
    regions = { polite: make('polite'), assertive: make('assertive') };
  }
  return assertive ? regions.assertive : regions.polite;
}

/** Announce message update to screen reader. */
export function announce(message: string, options?: { assertive?: boolean; element?: HTMLElement }) {
  const el = region(Boolean(options?.assertive));
  if (!el) return;
  el.textContent = '';
  window.setTimeout(() => {
    el.textContent = message;
  }, 50);
}

/** Announce an element's text to the screen reader. */
export function announceFromElement(el: HTMLElement, options?: { assertive?: boolean; element?: HTMLElement }) {
  const message = (el.getAttribute('aria-label') || el.innerText || '').trim();
  announce(message, options);
}
