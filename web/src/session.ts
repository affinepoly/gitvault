// The token lives in sessionStorage (this tab only), with an in-memory fallback.
const KEY = 'gitvault.token';
let memory: string | null = null;

function store(): Storage | null {
  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
}

export const session = {
  get: (): string | null => store()?.getItem(KEY) ?? memory,
  set(t: string): void {
    memory = t;
    store()?.setItem(KEY, t);
  },
  clear(): void {
    memory = null;
    store()?.removeItem(KEY);
  },
};
