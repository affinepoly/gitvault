// Ported from legacy packages/create-branch-button-ui/CreateBranchButton.tsx and
// components/NewBranchName.tsx (+ NewBranchName.module.css). Changed: the branch is created with
// `POST …/git/refs` at the source branch's head commit (legacy posted a Rails form); the fork
// source picker and live-reload channel are dropped (no forks API); on success the branch list is
// reloaded through `onCreated` instead of `window.location.reload()`. Server errors (rule
// violations, existing ref) are shown as legacy's FlashError, "Unable to create branch: …".
import {Button, Dialog, Flash, FormControl, TextInput, useFormControlForwardedProps} from '@primer/react'
import {clsx} from 'clsx'
import {useEffect, useRef, useState} from 'react'

import {ApiError} from '../../api'
import {createBranch} from '../../api/contents'
import {useApi} from '../../app/ApiContext'
import {useCurrentRepo} from '../../repos/RepoContext'
import {loadRefs, type RepoRefs} from '../../repos/use-refs'
import {branchNameProblem} from '../../code-view/edit/edit-helpers'
import {CopyToClipboardIconButton} from '../diff-file-header/CopyToClipboardIconButton'
import {RefSelector} from '../ref-selector/RefSelector'
import styles from './NewBranchName.module.css'

export function CreateBranchButton({onCreated}: {onCreated: () => void}) {
  const {loc, repo} = useCurrentRepo()
  const {api} = useApi()
  const [showModal, setShowModal] = useState(false)
  const [branchSource, setBranchSource] = useState(repo.default_branch)
  const [newBranchName, setNewBranchName] = useState('')
  const [errorMessage, setErrorMessage] = useState<string>()
  const [isCreating, setCreating] = useState(false)
  const [refs, setRefs] = useState<RepoRefs>()
  const showDialogButtonRef = useRef<HTMLButtonElement>(null)
  const branchNameInputRef = useRef<HTMLInputElement>(null)

  function resetData() {
    setErrorMessage(undefined)
    setNewBranchName('')
    setBranchSource(repo.default_branch)
  }

  useEffect(() => {
    if (!showModal) return
    requestAnimationFrame(() => branchNameInputRef.current?.focus())
    let live = true
    loadRefs(api, loc).then(
      r => live && setRefs(r),
      () => {},
    )
    return () => {
      live = false
    }
  }, [showModal, api, loc])

  async function create() {
    if (isCreating) return
    const name = newBranchName.trim()
    const problem = branchNameProblem(name)
    if (problem) {
      setErrorMessage(problem)
      branchNameInputRef.current?.focus()
      return
    }
    setCreating(true)
    try {
      const source = await api.commit(loc, branchSource)
      await createBranch(api, loc, name, source.sha)
      resetData()
      setShowModal(false)
      onCreated()
    } catch (e) {
      setErrorMessage(e instanceof ApiError || e instanceof Error ? e.message : String(e))
    } finally {
      setCreating(false)
    }
  }

  return (
    <>
      <Button
        ref={showDialogButtonRef}
        variant="primary"
        className="ml-3"
        onClick={() => {
          resetData()
          setShowModal(true)
        }}
      >
        New branch
      </Button>
      {showModal && (
        <Dialog
          title="Create a branch"
          width="large"
          onClose={() => {
            setShowModal(false)
            resetData()
          }}
          returnFocusRef={showDialogButtonRef}
          footerButtons={[
            {
              content: 'Cancel',
              buttonType: 'default',
              onClick: () => {
                setShowModal(false)
                resetData()
              },
            },
            {content: isCreating ? 'Creating…' : 'Create new branch', buttonType: 'primary', onClick: () => void create(), inactive: isCreating},
          ]}
        >
          {errorMessage && (
            <Flash variant="danger" className="mb-3" role="alert">
              Unable to create branch: {errorMessage}
            </Flash>
          )}
          <form
            onSubmit={ev => {
              ev.preventDefault()
              void create()
            }}
          >
            <FormControl>
              <FormControl.Label>New branch name</FormControl.Label>
              <div className={styles.NewBranchNameInputGroup}>
                <BranchNameInput ref={branchNameInputRef} newBranchName={newBranchName} setNewBranchName={setNewBranchName} />
                <div className={clsx('color-bg-subtle', styles.copyButtonContainer)}>
                  <CopyToClipboardIconButton
                    tooltipProps={{direction: 'nw'}}
                    textToCopy={newBranchName}
                    ariaLabel="Copy to clipboard"
                    className={styles.CopyToClipboardIconButton}
                  />
                </div>
              </div>
            </FormControl>
          </form>
          <div className="mt-3">
            <FormControl>
              <FormControl.Label className="mb-0">Source</FormControl.Label>
              {refs ? (
                <RefSelector
                  currentCommitish={branchSource}
                  defaultBranch={repo.default_branch}
                  refs={refs}
                  selectedRefType="branch"
                  getHref={() => ''}
                  onSelectItem={newRef => setBranchSource(newRef)}
                  closeOnSelect
                  types={['branch']}
                  hideShowAll
                />
              ) : (
                <Button inactive>{branchSource}</Button>
              )}
            </FormControl>
          </div>
        </Dialog>
      )}
    </>
  )
}

function BranchNameInput({
  ref,
  newBranchName,
  setNewBranchName,
}: {
  newBranchName: string
  setNewBranchName: (newName: string) => void
  ref?: React.Ref<HTMLInputElement>
}) {
  // The input is not a direct child of FormControl (legacy NewBranchName), so take its id/label wiring.
  const forwardedProps = useFormControlForwardedProps({})
  return (
    <TextInput
      block
      {...forwardedProps}
      className={clsx('color-bg-subtle', styles.TextInput)}
      value={newBranchName}
      onChange={e => setNewBranchName(e.target.value)}
      ref={ref}
    />
  )
}
