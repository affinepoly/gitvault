// Ported from legacy packages/repos-rules/components/ruleset/conditions/PanelHeader.tsx (imports re-pointed).
import {Heading} from '@primer/react'
import type {FC, ReactNode} from 'react'

interface PanelHeaderProps {
  title: string
  subtitle?: string
  as?: 'h2' | 'h3'
  trailing?: ReactNode
}

export const PanelHeader: FC<PanelHeaderProps> = ({title, subtitle, as = 'h2', trailing}) => {
  return (
    <>
      <div className="d-flex">
        <Heading as={as} className={`${as === 'h2' ? 'f4 text-normal' : 'f3 text-normal'}`}>
          {title}
        </Heading>
        {trailing}
      </div>
      {subtitle ? <span className="fgColor-muted">{subtitle}</span> : null}
    </>
  )
}
