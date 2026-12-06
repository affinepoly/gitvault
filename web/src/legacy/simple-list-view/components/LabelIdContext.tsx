// Legacy source: packages/simple-list-view/components/LabelIdContext.tsx (internal imports rewritten to local paths).
import {createContext, type ReactNode, use} from 'react'

const LabelIdContext = createContext<string | undefined>(undefined)

type LabelIdProviderProps = {
  children: ReactNode
  value: string
}

export const LabelIdProvider = ({children, value}: LabelIdProviderProps) => (
  <LabelIdContext value={value}>{children}</LabelIdContext>
)

export const useLabelId = () => {
  const context = use(LabelIdContext)
  if (!context) throw new Error('useLabelId must be used with LabelIdProvider.')
  return context
}
