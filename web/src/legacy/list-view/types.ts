// Reconstructed: packages/list-view/src/types.ts (type-only module, not in the bundle dump).
import type { CSSProperties } from 'react';

export type StylableProps = {
  className?: string;
  style?: CSSProperties;
};

/** `{containerClassName, containerStyle}` style props for a named inner element. */
export type PrefixedStylableProps<P extends string> = {
  [K in `${P}ClassName`]?: string;
} & {
  [K in `${P}Style`]?: CSSProperties;
};
