// Stand-in for the legacy feature-flags package: no server-side flags, everything is off.
export const isFeatureEnabled = (_name: string): boolean => false;
