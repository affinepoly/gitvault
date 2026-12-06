// Legacy source: packages/notifications-subscriptions-menu/components/ThreadList.tsx (internal imports rewritten to local paths).
import {useState, useCallback} from 'react'
import {Checkbox, FormControl} from '@primer/react'
import type {SelectPanelItemInput as ItemInput} from '@primer/react'
import DeferredFilterLabels from './DeferredFilterLabels'
import FooterActions from './FooterActions'
import {labelsCounterText} from '../utils/labels'
import {threadNameText} from '../utils/threads'
import styles from './ThreadList.module.css'
import type {LabelPickerLabel} from '../types'

export type ThreadType = {
  name: string
  enabled: boolean
  subscribed: boolean
}

interface ThreadListProps {
  subscribableThreadTypes: ThreadType[]
  showLabelSubscriptions: boolean
  cancelMenuCallback: () => void
  appliedThreads: string[]
  appliedLabels: ItemInput[] | LabelPickerLabel[]
  saveThreads: (selectedThreads: string[], selectedLabels: ItemInput[] | LabelPickerLabel[]) => Promise<unknown>
  showError: boolean
  isSavingThreads?: boolean
  repo: string
}

function ThreadList(props: ThreadListProps) {
  const [selectedThreads, setSelectedThreads] = useState<string[]>(() => {
    const initialThreads = [...props.appliedThreads]
    if (props.appliedLabels.length > 0 && !initialThreads.includes('Issue')) {
      initialThreads.push('Issue')
    }
    return initialThreads
  })
  const [selectedLabels, setSelectedLabels] = useState<ItemInput[] | LabelPickerLabel[]>(props.appliedLabels)
  const [labelsText, setLabelsText] = useState<string>(() => labelsCounterText(props.appliedLabels))
  const [owner, repoName] = props.repo.split('/')

  // Toggle thread selection menu
  const toggleThread = useCallback(
    (optionThread: string) => {
      if (selectedThreads && selectedThreads.includes(optionThread)) {
        setSelectedThreads(selectedThreads.filter(thread => thread !== optionThread))
      } else {
        setSelectedThreads([...selectedThreads, optionThread])
      }
    },
    [selectedThreads],
  )

  const onChangeLabels = useCallback((selected: ItemInput[] | LabelPickerLabel[]) => {
    setSelectedLabels(selected)
    setLabelsText(labelsCounterText(selected))
  }, [])

  return (
    <>
      <div className={styles.threadContent}>
        {props.subscribableThreadTypes.map((thread, index) => (
          <div
            // eslint-disable-next-line @eslint-react/no-array-index-key
            key={index}
            className={styles.threadRow}
            style={
              index === props.subscribableThreadTypes.length - 1
                ? {}
                : {
                    borderBottom: '1px solid var(--borderColor-default, var(--color-border-default))',
                  }
            }
          >
            <FormControl>
              <Checkbox checked={selectedThreads.includes(thread.name)} onChange={() => toggleThread(thread.name)} />
              <FormControl.Label>{threadNameText(thread.name)}</FormControl.Label>
            </FormControl>
            {!thread.enabled ? (
              <p className={styles.threadDisabledMessage}>
                {threadNameText(thread.name)} are not enabled for this repository
              </p>
            ) : null}
            <div aria-live="polite">
              {thread.name === 'Issue' && props.showLabelSubscriptions && selectedThreads.includes('Issue') ? (
                <div className={styles.filterContainer}>
                  <DeferredFilterLabels
                    owner={owner || ''}
                    repo={repoName || ''}
                    selectedLabels={selectedLabels as LabelPickerLabel[]}
                    labelsText={labelsText}
                    onSelectionChange={onChangeLabels}
                  />
                </div>
              ) : null}
            </div>
          </div>
        ))}
      </div>
      <FooterActions
        onCancel={props.cancelMenuCallback}
        onApply={() => props.saveThreads(selectedThreads, selectedLabels)}
        showError={props.showError}
        disabled={selectedThreads.length === 0 || props.isSavingThreads}
      />
    </>
  )
}

export default ThreadList
