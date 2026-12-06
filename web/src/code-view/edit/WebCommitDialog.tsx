/*
 * Ported from the legacy frontend: packages/web-commit-dialog/WebCommitDialog.tsx
 * (+ WebCommitDialog.module.css, CommitButton.tsx). Changes: `webCommitInfo` (Rails payload) is
 * reduced to what the REST API tells us (`protectedBranch` from `GET …/branches/{name}`); the
 * commit email select, DCO sign-off, Copilot message generation, rule-violation list, file
 * checkboxes and TextExpander suggestions are dropped (no backing endpoints); FlashError is a
 * danger Flash showing the server's message (for example a protected-branch rejection).
 */
import { GitPullRequestIcon } from '@primer/octicons-react';
import { Button, Dialog, Flash, FormControl, Link, Radio, RadioGroup, Textarea, TextInput } from '@primer/react';
import { useEffect, useRef, useState } from 'react';

import { branchNameProblem } from './edit-helpers';
import styles from './WebCommitDialog.module.css';

const PR_HELP = 'https://docs.github.com/pull-requests/collaborating-with-pull-requests/proposing-changes-to-your-work-with-pull-requests/about-pull-requests';

export type WebCommitDialogState = 'closed' | 'pending' | 'saving';

export interface WebCommitDialogProps {
  refName: string;
  placeholderMessage: string;
  message: string;
  setMessage: (m: string) => void;
  description: string;
  setDescription: (d: string) => void;
  isQuickPull: boolean;
  setIsQuickPull: (q: boolean) => void;
  prTargetBranch: string;
  setPRTargetBranch: (b: string) => void;
  defaultNewBranchName: string;
  /** The ref is a protected branch: direct commits may be rejected by the server. */
  protectedBranch: boolean;
  /** Hide the "new branch" choice (legacy: forks and empty repositories). */
  disableQuickPull?: boolean;
  dialogState: WebCommitDialogState;
  setDialogState: (s: WebCommitDialogState) => void;
  onSave: () => void;
  errorMessage?: string;
  returnFocusRef?: React.RefObject<HTMLElement | null>;
}

export function WebCommitDialog(props: WebCommitDialogProps) {
  const { refName, isQuickPull, setIsQuickPull, prTargetBranch, dialogState, setDialogState, errorMessage, disableQuickPull } = props;
  const isSaving = dialogState === 'saving';
  const [branchProblem, setBranchProblem] = useState<string | null>(null);
  const branchNameInputRef = useRef<HTMLInputElement>(null);
  const commitMessageInputRef = useRef<HTMLInputElement>(null);
  const flashErrorRef = useRef<HTMLDivElement>(null);
  const isIMEOpen = useRef(false);

  useEffect(() => {
    commitMessageInputRef.current?.focus();
  }, []);
  useEffect(() => {
    if (errorMessage) flashErrorRef.current?.focus();
  }, [errorMessage]);

  const webCommitTitle = isQuickPull ? 'Propose changes' : 'Commit changes';
  const quickPullChoice = !disableQuickPull;

  const saveHandler = () => {
    if (isSaving) return;
    if (isQuickPull && quickPullChoice) {
      const problem = branchNameProblem(prTargetBranch || props.defaultNewBranchName);
      if (problem) {
        setBranchProblem(problem);
        branchNameInputRef.current?.focus();
        return;
      }
    }
    setBranchProblem(null);
    props.onSave();
  };

  return (
    <Dialog
      onClose={(gesture) => {
        if (gesture !== 'close-button' && gesture !== 'escape') return;
        if (!isIMEOpen.current && !isSaving) setDialogState('closed');
      }}
      title={webCommitTitle}
      returnFocusRef={props.returnFocusRef}
      width="large"
      renderFooter={() => (
        <div className={styles.WebCommitDialogFooterActions}>
          <Button onClick={() => setDialogState('closed')} disabled={isSaving}>
            Cancel
          </Button>
          <Button onClick={saveHandler} aria-disabled={isSaving} inactive={isSaving} variant="primary" data-testid="submit-commit-button">
            {isSaving ? 'Saving...' : webCommitTitle}
          </Button>
        </div>
      )}
      className={styles.WebCommitDialogDialog}
    >
      {errorMessage ? (
        <Flash variant="danger" className={styles.flashError} ref={flashErrorRef} tabIndex={-1} role="alert">
          There was an error committing your changes: {errorMessage}
        </Flash>
      ) : null}
      <form
        onSubmit={(event) => {
          event.preventDefault();
          saveHandler();
        }}
      >
        <FormControl id="commit-message-input">
          <FormControl.Label className={styles.commitMessageLabel}>
            <span>Commit message</span>
          </FormControl.Label>
          <TextInput
            onChange={(e) => props.setMessage(e.target.value)}
            placeholder={props.placeholderMessage}
            value={props.message}
            ref={commitMessageInputRef}
            className={styles.commitMessageInput}
          />
        </FormControl>

        <FormControl id="commit-description-input" className={styles.commitDescription}>
          <FormControl.Label>Extended description</FormControl.Label>
          <Textarea
            value={props.description}
            onChange={(e) => props.setDescription(e.target.value)}
            placeholder="Add an optional extended description..."
            onCompositionStart={() => (isIMEOpen.current = true)}
            onCompositionEnd={() => (isIMEOpen.current = false)}
            className={styles.commitDescriptionInput}
            resize="vertical"
          />
        </FormControl>

        {quickPullChoice ? (
          <RadioGroup name="pr-choice" onChange={(v) => setIsQuickPull(v === 'pr')}>
            <RadioGroup.Label visuallyHidden>Direct commit or PR</RadioGroup.Label>
            <FormControl>
              <Radio value="direct" checked={!isQuickPull} onChange={() => setIsQuickPull(false)} />
              <FormControl.Label className={styles.commitOptionLabel}>
                Commit directly to the <pre className={styles.branchNamePre}>{refName}</pre> branch
              </FormControl.Label>
              {props.protectedBranch && !isQuickPull ? (
                <FormControl.Caption>
                  <pre className={styles.branchNamePre}>{refName}</pre> is a{' '}
                  <Link href={PR_HELP} inline>
                    protected branch
                  </Link>
                  ; its rules may require a pull request.
                </FormControl.Caption>
              ) : null}
            </FormControl>
            <FormControl>
              <Radio value="pr" checked={isQuickPull} onChange={() => setIsQuickPull(true)} />
              <FormControl.Label className={styles.FormControl_Label}>
                Create a <strong>new branch</strong> for this commit and start a pull request{' '}
                <Link href={PR_HELP} inline className={styles.pullRequestHelpLink}>
                  Learn more about pull requests
                </Link>
              </FormControl.Label>
            </FormControl>
            {isQuickPull ? (
              <div className={styles.quickPullBranchInputContainer}>
                <FormControl id="branch-name-input">
                  <FormControl.Label visuallyHidden>Branch name</FormControl.Label>
                  <TextInput
                    ref={branchNameInputRef}
                    aria-label="PR target branch"
                    leadingVisual={GitPullRequestIcon}
                    onChange={(e) => props.setPRTargetBranch(e.target.value)}
                    placeholder={props.defaultNewBranchName}
                    value={prTargetBranch}
                    className={styles.branchNameInput}
                  />
                  {branchProblem ? <FormControl.Validation variant="error">{branchProblem}</FormControl.Validation> : null}
                </FormControl>
              </div>
            ) : null}
          </RadioGroup>
        ) : null}
      </form>
    </Dialog>
  );
}
