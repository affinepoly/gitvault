/**
 * Local equivalent of the legacy `safe-storage` package (same API, no stats):
 * Storage access that never throws and supports a TTL.
 */
type StorageBackend = 'sessionStorage' | 'localStorage';

type SafeStorageOptions = { throwQuotaErrorsOnSet: boolean; ttl?: number; sendCacheStats?: boolean };

export default function safeStorage<T = string>(
  storageKey: StorageBackend,
  options: SafeStorageOptions = { throwQuotaErrorsOnSet: false },
  global: Window | undefined = typeof window === 'undefined' ? undefined : window,
  deserialize: (value: string) => T = (value) => value as unknown as T,
  serialize: (value: T) => string = (value: T) => value as unknown as string,
) {
  let storage: Storage | null = null;
  try {
    storage = global ? global[storageKey] : null;
  } catch {
    storage = null;
  }

  function removeItem(key: string) {
    try {
      storage?.removeItem(key);
    } catch {
      /* unavailable */
    }
  }

  function getItem(key: string, now: number = Date.now()): T | null {
    try {
      const value = storage?.getItem(key);
      if (!value) return null;
      const expiryKey = `${key}:expiry`;
      const expiry = Number(storage?.getItem(expiryKey));
      if (expiry && now > expiry) {
        removeItem(key);
        removeItem(expiryKey);
        return null;
      }
      return deserialize(value);
    } catch {
      return null;
    }
  }

  function setItem(key: string, value: T, now: number = Date.now()) {
    try {
      storage?.setItem(key, serialize(value));
      if (options.ttl) storage?.setItem(`${key}:expiry`, String(now + options.ttl));
    } catch (error) {
      if (options.throwQuotaErrorsOnSet && error instanceof Error && error.message.toLowerCase().includes('quota')) throw error;
    }
  }

  return {
    getItem,
    setItem,
    removeItem,
    clear: () => storage?.clear(),
    key: (i: number) => storage?.key(i) ?? null,
    get length() {
      return storage?.length ?? 0;
    },
  };
}
