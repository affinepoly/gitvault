/*
 * Comment box with Write / Preview tabs. Legacy sources: packages/comment-box/CommentBox.tsx,
 * components/SaveButton.tsx; packages/markdown-editor/MarkdownEditor.tsx (ClassicMarkdownEditor),
 * MarkdownInput.tsx, Toolbar.tsx (DefaultToolbarButtons), ToolbarButton.tsx, Footer.tsx; and
 * packages/markdown-editor-view-switch/tab-nav.tsx. CSS modules are copied unchanged.
 *
 * Changed: the preview is rendered in the browser (no markdown endpoint); the formatting buttons
 * apply the same Markdown edits as legacy's FormattingTools directly on the textarea. Not ported:
 * file uploads (no upload endpoint), saved replies, slash commands, @-mention / #-reference
 * autocomplete, suggested changes, the hybrid editor.
 */
import {
  BoldIcon,
  CodeIcon,
  CrossReferenceIcon,
  HeadingIcon,
  ItalicIcon,
  LinkIcon,
  ListOrderedIcon,
  ListUnorderedIcon,
  MentionIcon,
  QuoteIcon,
  TasklistIcon,
  type Icon,
} from '@primer/octicons-react'
import {Button, Textarea} from '@primer/react'
import {ActionBar} from '@primer/react/experimental'
import {clsx} from 'clsx'
import {useId, useImperativeHandle, useRef, useState} from 'react'

import {MarkdownViewer} from '../markdown-viewer/MarkdownViewer'
import commentBoxStyles from './CommentBox.module.css'
import footerStyles from './Footer.module.css'
import {applyFormat, type FormatKind} from './format'
import styles from './MarkdownEditor.module.css'
import inputStyles from './MarkdownInput.module.css'
import tabStyles from './tab-nav.module.css'
import toolbarStyles from './Toolbar.module.css'
import toolbarButtonStyles from './ToolbarButton.module.css'

export type CommentBoxHandle = {
  focus: () => void
  appendText: (text: string) => void
}

export type CommentBoxProps = {
  value: string
  onChange: (value: string) => void
  onSave?: () => void
  onCancel?: () => void
  placeholder?: string
  label?: string
  labelledBy?: string
  disabled?: boolean
  /** Extra buttons rendered left of the save button (e.g. the close/reopen issue actions). */
  actions?: React.ReactNode
  saveButtonText?: string
  buttonSize?: 'small' | 'medium'
  minHeightLines?: number
  className?: string
  issueHref?: (n: number) => string
  userHref?: (login: string) => string
  ref?: React.Ref<CommentBoxHandle>
}

type ViewMode = 'edit' | 'preview'

const TOOLBAR: Array<Array<{kind: FormatKind; icon: Icon; label: string}>> = [
  [
    {kind: 'heading', icon: HeadingIcon, label: 'Heading'},
    {kind: 'bold', icon: BoldIcon, label: 'Bold'},
    {kind: 'italic', icon: ItalicIcon, label: 'Italic'},
    {kind: 'quote', icon: QuoteIcon, label: 'Quote'},
    {kind: 'code', icon: CodeIcon, label: 'Code'},
    {kind: 'link', icon: LinkIcon, label: 'Link'},
  ],
  [
    {kind: 'unordered-list', icon: ListUnorderedIcon, label: 'Unordered list'},
    {kind: 'ordered-list', icon: ListOrderedIcon, label: 'Numbered list'},
    {kind: 'task-list', icon: TasklistIcon, label: 'Task list'},
  ],
  [
    {kind: 'mention', icon: MentionIcon, label: 'Mention'},
    {kind: 'reference', icon: CrossReferenceIcon, label: 'Reference'},
  ],
]

export function TabNavViewSwitch({
  selectedView,
  onViewSelect,
  disabled,
}: {
  selectedView: ViewMode
  onViewSelect: (view: ViewMode) => void
  disabled?: boolean
}) {
  return (
    <div className={tabStyles.viewSwitch}>
      <nav aria-label="View mode" className={tabStyles.tabNav}>
        <div role="tablist" aria-label="View mode" className={tabStyles.tabList}>
          {(['edit', 'preview'] as const).map(view => (
            <button
              key={view}
              type="button"
              role="tab"
              aria-selected={selectedView === view}
              disabled={disabled}
              className={clsx(tabStyles.tabNavLink, selectedView === view && tabStyles.active)}
              onClick={() => onViewSelect(view)}
            >
              {view === 'edit' ? 'Write' : 'Preview'}
            </button>
          ))}
        </div>
      </nav>
    </div>
  )
}

export function CommentBox({
  ref,
  value,
  onChange,
  onSave,
  onCancel,
  placeholder = 'Use Markdown to format your comment',
  label = 'Markdown Editor',
  labelledBy,
  disabled = false,
  actions,
  saveButtonText = 'Comment',
  buttonSize = 'medium',
  minHeightLines = 5,
  className,
  issueHref,
  userHref,
}: CommentBoxProps) {
  const id = useId()
  const [viewMode, setViewMode] = useState<ViewMode>('edit')
  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const [inputHeight, setInputHeight] = useState<number>()

  useImperativeHandle(
    ref,
    () => ({
      focus: () => {
        setViewMode('edit')
        requestAnimationFrame(() => textareaRef.current?.focus())
      },
      appendText: (text: string) => {
        setViewMode('edit')
        onChange(value ? `${value}${value.endsWith('\n') ? '' : '\n\n'}${text}` : text)
        requestAnimationFrame(() => textareaRef.current?.focus())
      },
    }),
    [onChange, value],
  )

  const format = (kind: FormatKind) => {
    const el = textareaRef.current
    if (!el || disabled) return
    const {text, selectionStart, selectionEnd} = applyFormat(el.value, el.selectionStart, el.selectionEnd, kind)
    onChange(text)
    requestAnimationFrame(() => {
      el.focus()
      el.setSelectionRange(selectionStart, selectionEnd)
    })
  }

  const selectView = (view: ViewMode) => {
    if (view === 'preview' && textareaRef.current) setInputHeight(textareaRef.current.offsetHeight)
    setViewMode(view)
  }

  const canSave = value.trim().length > 0 && !disabled

  return (
    <div className={clsx(styles.container, commentBoxStyles.commentBoxContainer, className)}>
      <fieldset className={styles.fieldSet} disabled={disabled} aria-labelledby={labelledBy}>
        <legend className="sr-only">{label}</legend>
        <div className={clsx(viewMode === 'edit' ? styles.writeWrapper : styles.previewWrapper, disabled && styles.disabled)}>
          <div className={styles.header}>
            <div className={styles.viewSwitchWrapper}>
              <TabNavViewSwitch selectedView={viewMode} onViewSelect={selectView} disabled={disabled} />
            </div>
            {viewMode === 'edit' ? (
              <div className={toolbarStyles.toolbar}>
                <ActionBar aria-label="Formatting tools" className={toolbarStyles.actionBar} gap="none">
                  {TOOLBAR.flatMap((group, gi) => [
                    ...(gi > 0 ? [<ActionBar.Divider key={`d${gi}`} />] : []),
                    ...group.map(b => (
                      <ActionBar.IconButton
                        key={b.kind}
                        icon={b.icon}
                        aria-label={b.label}
                        variant="invisible"
                        disabled={disabled}
                        onMouseDown={(e: React.MouseEvent) => e.preventDefault()}
                        onClick={() => format(b.kind)}
                        className={toolbarButtonStyles.iconButton}
                      />
                    )),
                  ])}
                </ActionBar>
              </div>
            ) : (
              <div style={{flex: 1}} />
            )}
          </div>
          <div className={clsx(inputStyles.inputWrapper, viewMode !== 'edit' && inputStyles.displayNone)}>
            <Textarea
              id={id}
              ref={textareaRef}
              placeholder={placeholder}
              disabled={disabled}
              aria-label={labelledBy ? undefined : 'Markdown value'}
              aria-labelledby={labelledBy}
              value={value}
              onChange={e => onChange(e.target.value)}
              onKeyDown={e => {
                if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && canSave) {
                  e.preventDefault()
                  onSave?.()
                }
              }}
              className={inputStyles.textArea}
              rows={minHeightLines}
              block
              resize="vertical"
              style={{flex: 'auto'}}
            />
          </div>
          {viewMode === 'preview' && (
            <div
              aria-live="polite"
              tabIndex={-1}
              className={styles.previewViewerWrapper}
              style={{minHeight: inputHeight ? `calc(${inputHeight}px + 2 * var(--base-size-8))` : undefined}}
            >
              <h2 className={styles.previewHeader}>Rendered Markdown Preview</h2>
              <MarkdownViewer markdown={value} issueHref={issueHref} userHref={userHref} emptyText="Nothing to preview" />
            </div>
          )}
        </div>
        <div className={footerStyles.footer} data-testid="markdown-editor-footer">
          <div className={footerStyles.footerWrapper} />
          <div className={footerStyles.childrenStyling}>
            {onCancel && (
              <Button variant="default" size={buttonSize} onClick={onCancel}>
                Cancel
              </Button>
            )}
            {actions}
            {onSave && (
              <Button variant="primary" size={buttonSize} onClick={canSave ? onSave : undefined} disabled={!canSave}>
                {saveButtonText}
              </Button>
            )}
          </div>
        </div>
      </fieldset>
    </div>
  )
}
