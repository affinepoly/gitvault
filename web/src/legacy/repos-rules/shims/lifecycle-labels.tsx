// Stand-in for the legacy @gitvault-ui/lifecycle-labels package (BetaLabel / AlphaLabel), which
// renders a Primer Label with the lifecycle name.
import {Label} from '@primer/react'

export const BetaLabel = ({className}: {className?: string}) => (
  <Label variant="success" className={className}>
    Beta
  </Label>
)

export const AlphaLabel = ({className}: {className?: string}) => (
  <Label variant="attention" className={className}>
    Alpha
  </Label>
)
