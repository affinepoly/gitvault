// Legacy source: packages/list-view/src/ListItem/AlignmentContext.tsx (internal imports rewritten to local paths).
import {createContext, type PropsWithChildren, use, useMemo} from 'react'

export type AlignmentType = 'top' | 'center'

export type AlignmentContextProps = {
  /**
   * Alignment for the leading content
   */
  alignment: AlignmentType
}

const AlignmentContext = createContext<AlignmentContextProps>({alignment: 'top'})

export const AlignmentProvider = ({alignment, children}: PropsWithChildren<{alignment?: AlignmentType}>) => {
  const contextProps = useMemo(() => ({alignment: alignment ?? 'top'}) satisfies AlignmentContextProps, [alignment])
  return <AlignmentContext value={contextProps}>{children}</AlignmentContext>
}
AlignmentProvider.displayName = 'ListItemAlignmentProvider'

export const useListItemAlignment = () => {
  return use(AlignmentContext)
}
