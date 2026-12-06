// Legacy source: packages/notifications-subscriptions-menu/components/DeferredFilterLabels.tsx.
// Ported: the `item-picker-label-tsq` LabelPicker (GraphQL) is replaced by a multi-select
// ActionMenu over `GET /repos/{owner}/{repo}/labels`, with the same anchor button.
import {useCallback, useEffect, useState} from 'react'
import {ActionList, ActionMenu, Button} from '@primer/react'
import {TriangleDownIcon} from '@primer/octicons-react'

import {repoBase} from '../../../api/http'
import {useApi} from '../../../app/ApiContext'
import type {LabelPickerLabel} from '../types'

interface DeferredFilterLabelsProps {
  owner: string
  repo: string
  selectedLabels: LabelPickerLabel[]
  labelsText: string
  onSelectionChange: (selected: LabelPickerLabel[]) => void
}

function DeferredFilterLabels({owner, repo, selectedLabels, labelsText, onSelectionChange}: DeferredFilterLabelsProps) {
  const {api} = useApi()
  const [open, setOpen] = useState(false)
  const [labels, setLabels] = useState<LabelPickerLabel[] | null>(null)

  useEffect(() => {
    if (!open || labels) return
    let live = true
    api
      .get<LabelPickerLabel[]>(`${repoBase(owner, repo)}/labels?per_page=100`)
      .then(
        l => live && setLabels(l),
        () => live && setLabels([]),
      )
    return () => {
      live = false
    }
  }, [api, owner, repo, open, labels])

  const toggle = useCallback(
    (label: LabelPickerLabel) => {
      const isSelected = selectedLabels.some(l => l.id === label.id)
      onSelectionChange(isSelected ? selectedLabels.filter(l => l.id !== label.id) : [...selectedLabels, label])
    },
    [selectedLabels, onSelectionChange],
  )

  return (
    <ActionMenu open={open} onOpenChange={setOpen}>
      <ActionMenu.Anchor>
        <Button trailingAction={TriangleDownIcon} aria-haspopup="dialog">
          <span className="color-fg-muted">Labels: </span>
          <span id="select-labels">{labelsText}</span>
        </Button>
      </ActionMenu.Anchor>
      <ActionMenu.Overlay width="medium">
        <ActionList selectionVariant="multiple" aria-label="Select labels">
          <ActionList.GroupHeading>Select labels</ActionList.GroupHeading>
          {labels === null ? <ActionList.Item disabled>Loading…</ActionList.Item> : null}
          {labels?.length === 0 ? <ActionList.Item disabled>No labels</ActionList.Item> : null}
          {labels?.map(label => (
            <ActionList.Item key={label.id} selected={selectedLabels.some(l => l.id === label.id)} onSelect={() => toggle(label)}>
              {label.name}
              {label.description ? <ActionList.Description variant="block">{label.description}</ActionList.Description> : null}
            </ActionList.Item>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  )
}

export default DeferredFilterLabels
