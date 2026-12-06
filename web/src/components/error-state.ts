/** State transitions of the error boundary (kept free of React/Primer imports for unit tests). */
export interface BoundaryState {
  error: Error | null;
  key: string | undefined;
}

export const caughtState = (error: unknown): Partial<BoundaryState> => ({ error: error instanceof Error ? error : new Error(String(error)) });

/** A new reset key (the route changed) clears the error. */
export const resetState = (resetKey: string | undefined, state: BoundaryState): Partial<BoundaryState> | null =>
  resetKey !== state.key ? { error: null, key: resetKey } : null;
