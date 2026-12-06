// @ts-check
// The token lives in sessionStorage (this tab only), with an in-memory fallback.
const KEY = 'gitvault.token';
let memory = /** @type {string|null} */ (null);

function store() {
  try { return window.sessionStorage; } catch { return null; }
}

export const session = {
  /** @returns {string|null} */
  get: () => store()?.getItem(KEY) ?? memory,
  /** @param {string} t */
  set(t) { memory = t; store()?.setItem(KEY, t); },
  clear() { memory = null; store()?.removeItem(KEY); },
};
