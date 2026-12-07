/**
 * Ported from /work/frontend/packages/actions-secrets-variables-list/ActionsSecretsVariablesList.tsx.
 * Changes: `operations` (REST writes) is threaded to the dialogs and the table action instead of
 * Rails URLs taking form posts; the delete dialog also gets the item name; variable values are
 * shown as returned by the REST API (plain text; the Rails payload base64-encoded them, so the
 * Buffer decoding is gone); CopyToClipboardIconButton comes from the local diff-file-header port.
 * `tmp-mb-5` is `mb-5` (the `tmp-` utility aliases are not in @primer/css 22).
 * Secret values never reach this component: secret items carry names and dates only.
 */
import {PencilIcon, LockIcon, TrashIcon} from '@primer/octicons-react'
import {DataTable, Table, createColumnHelper} from '@primer/react/experimental'
import { IconButton, Link, Truncate } from '@primer/react'
import { RelativeTime } from '../../components/RelativeTime'
import {CopyToClipboardIconButton} from '../diff-file-header/CopyToClipboardIconButton'
import {clsx} from 'clsx'
import styles from './ActionsSecretsVariablesList.module.css'

import {useMemo, useState} from 'react'
import {FormDialog} from './FormDialog'
import {DeleteDialog} from './DeleteDialog'
import {DescriptionElement} from './DescriptionElement'
import {TableBlankstate} from './ActionsSecretsVariablesBlankstate'
import {TableAction} from './TableAction'

import {ListMode, ItemsScope, FormMode} from './types'
import type {CrudUrls, ActionsSecretsVariablesListProps, Item, RowData} from './types'
import {capitalize} from './util'

export function ActionsSecretsVariablesList({
  items,
  overrides,
  scope,
  environmentUrls,
  crudUrls,
  tableActionProps,
  mode,
  // eslint-disable-next-line @eslint-react/no-unstable-default-props
  description = {text: '', contextUrl: ''},
  isPrivateRepoInFreeOrg = false,
  hideName = false,
  initialSortColumn = 'name',
  operations,
}: ActionsSecretsVariablesListProps) {
  const lowerCaseScope = scope.toLowerCase()
  const isEditableInScope = crudUrls !== undefined
  const tableName = `${scope} ${mode}s`

  const columnHelper = createColumnHelper<RowData>()
  const columns = []

  const [deleteDialogStates, setDeleteDialogStates] = useState(() => new Map<string, boolean>())
  const [saveDialogStates, setSaveDialogStates] = useState(() => new Map<string, boolean>())
  const [itemsState, setItemsState] = useState(items)
  const [crudUrlsState, setCrudUrlsState] = useState(crudUrls)

  function setIsDeleteDialogOpenForRow(open: boolean, rowId: string) {
    const updatedDialogStates = new Map(deleteDialogStates)
    updatedDialogStates.set(rowId, open)
    setDeleteDialogStates(updatedDialogStates)
  }

  function setIsSaveDialogOpenForRow(open: boolean, rowId: string) {
    const updatedDialogStates = new Map(saveDialogStates)
    updatedDialogStates.set(rowId, open)
    setSaveDialogStates(updatedDialogStates)
  }

  function handleUpdateTableData(item: Item, url: string, formMode: FormMode) {
    if (!item) {
      return
    }

    // Add item or update existing item
    if (formMode === FormMode.add) {
      setItemsState(currentItems => [...currentItems, item])
    } else {
      const index = itemsState.findIndex(i => i.name === item.name)
      if (index !== -1) {
        const newItems = [...itemsState]
        newItems[index] = item
        setItemsState(newItems)
      }
    }

    // Update crudUrls
    setCrudUrlsState(prev => {
      if (!prev) return prev
      const editChanged = prev.editUrls !== undefined && prev.editUrls[item.name] !== url
      const deleteChanged = prev.deleteUrls !== undefined && prev.deleteUrls[item.name] !== url
      if (!editChanged && !deleteChanged) return prev
      const next: CrudUrls = {...prev}
      if (editChanged) next.editUrls = {...prev.editUrls, [item.name]: url}
      if (deleteChanged) next.deleteUrls = {...prev.deleteUrls, [item.name]: url}
      return next
    })
  }

  function handleDeleteTableData(itemName: string) {
    setItemsState(currentItems => currentItems.filter(i => i.name !== itemName))
  }

  const tableAction = (
    <TableAction
      url={tableActionProps.url}
      mode={mode}
      message={tableActionProps.message}
      useDialog={tableActionProps.useDialog}
      isEditableInScope={isEditableInScope}
      publicKey={tableActionProps.publicKey}
      keyId={tableActionProps.keyId}
      tableDataUpdater={handleUpdateTableData}
      operations={operations}
    />
  )

  // Construct a new array of data with all the items
  const tableData = useMemo(
    () => generateRowData(itemsState, scope, overrides, crudUrlsState, mode, isEditableInScope, environmentUrls),
    [crudUrlsState, environmentUrls, isEditableInScope, itemsState, mode, overrides, scope],
  )

  if (tableData.length > 0 && !isPrivateRepoInFreeOrg) {
    // Name column
    if (!hideName) {
      columns.push(
        columnHelper.column({
          id: 'name',
          header: 'Name',
          field: 'id',
          sortBy: 'alphanumeric',
          width: 'growCollapse',
          renderCell: row => {
            let overrideMessage = ''
            if (row.override && scope === ItemsScope.Organization) {
              overrideMessage = `This ${mode} is overridden by a repository ${mode}`
            } else if (row.override && scope === ItemsScope.Repository) {
              overrideMessage = `This ${mode} overrides an organization ${mode}`
            }
            if (overrideMessage === '') {
              return (
                <Truncate inline title={row.id} className={styles.truncate}>
                  <LockIcon className="mr-2" />
                  <code data-testid={`${row.id}-name`}>{row.name}</code>
                </Truncate>
              )
            } else {
              return (
                <Truncate inline title={row.id} className={clsx('d-flex flex-items-center', styles.truncate)}>
                  <LockIcon className="mr-2" />
                  <Truncate inline title={row.id} className={styles.truncate}>
                    <div className="d-flex flex-column">
                      <Truncate inline title={row.id} className={styles.truncate}>
                        <code data-testid={`${row.id}-name`}>{row.name}</code>
                      </Truncate>
                      <Truncate inline title={overrideMessage} className={styles.truncateAttention}>
                        <span className={styles.attentionText}>{overrideMessage}</span>
                      </Truncate>
                    </div>
                  </Truncate>
                </Truncate>
              )
            }
          },
        }),
      )
    }

    // Private registry columns
    if (scope === ItemsScope.OrgPrivateRegistry) {
      // Registry Type column
      columns.push(
        columnHelper.column({
          id: 'type',
          header: 'Type',
          field: 'registryType',
          sortBy: 'alphanumeric',
          width: 'growCollapse',
          renderCell: row => {
            if (row.registryType) {
              return (
                <Truncate inline title={row.registryType} className={styles.truncate}>
                  <LockIcon className="mr-2" />
                  <code data-testid={`${row.id}-registry-type`}>{row.registryType}</code>
                </Truncate>
              )
            }
          },
        }),
      )

      // URL column
      columns.push(
        columnHelper.column({
          id: 'url',
          header: 'URL',
          field: 'registryUrl',
          sortBy: 'alphanumeric',
          width: 'growCollapse',
          renderCell: row => {
            if (row.registryUrl) {
              return (
                <code title={row.registryUrl} className={styles.registryUrl} data-testid={`${row.id}-registry-url`}>
                  {row.registryUrl}
                </code>
              )
            }
          },
        }),
      )
    }

    // Variable value column
    if (mode === ListMode.variable) {
      columns.push(
        columnHelper.column({
          header: 'Value',
          field: 'value',
          sortBy: 'alphanumeric',
          width: 'growCollapse',
          renderCell: row => {
            if (row.value) {
              return (
                <div className={styles.valueCell}>
                  <Truncate inline as="span" title={row.value} className={styles.truncate}>
                    <span className={styles.smallText}>{row.value}</span>
                  </Truncate>
                  <CopyToClipboardIconButton
                    textToCopy={row.value}
                    ariaLabel={`Copy value of ${row.name}`}
                    size="small"
                  />
                </div>
              )
            }
          },
        }),
      )
    }

    // Environment column, only show if we're not on the environment page
    if (scope === ItemsScope.Environment && !tableActionProps?.useDialog) {
      columns.push(
        columnHelper.column({
          header: 'Environment',
          field: 'environment',
          sortBy: 'alphanumeric',
          width: 'growCollapse',
          renderCell: row => {
            if (row.environment && row.environmentUrl) {
              return (
                <Truncate inline title={row.environment} className={styles.truncate}>
                  <Link href={row.environmentUrl} data-testid={`${row.id}-env-link`}>
                    {row.environment}
                  </Link>
                </Truncate>
              )
            }
            return null
          },
        }),
      )
    }

    // Visibility column
    const hasVisibilityDescription = itemsState.some(i => i.visibility_description)
    if (hasVisibilityDescription) {
      columns.push(
        columnHelper.column({
          header: 'Visibility',
          field: 'visibility',
          width: 'auto',
          sortBy: (a: RowData, b: RowData) => {
            // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
            const va = a.visibility!
            // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
            const vb = b.visibility!
            // Order "All repos" first, then "Private / Internal", then "N repositories" in descending order
            const isNumberedEntry = (entry: string) => /(\d|,)+ repositor(y|ies)/.test(entry)

            if (isNumberedEntry(va) && isNumberedEntry(vb)) {
              // Match numbers, strip commas, and parse the result
              // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
              const numA = parseInt(va.match(/(\d|,)+/)![0].replace(/,/g, ''))
              // eslint-disable-next-line @typescript-eslint/no-non-null-assertion
              const numB = parseInt(vb.match(/(\d|,)+/)![0].replace(/,/g, ''))
              return numB - numA
            }

            if (va === 'all repositories') return -1
            if (vb === 'all repositories') return 1
            if (va === 'private and internal repositories') return -1
            if (vb === 'private and internal repositories') return 1

            // Alphabetically works for All/Private in this case
            return va.localeCompare(vb)
          },
          renderCell: row => {
            if (row.visibility) {
              return (
                <Truncate inline title={row.visibility} className={styles.truncateVisibility}>
                  <span className={styles.smallText}>{capitalize(row.visibility)}</span>
                </Truncate>
              )
            }
            return null
          },
        }),
      )
    }

    // Last updated column
    columns.push(
      columnHelper.column({
        header: () => {
          return (
            <Truncate inline title="Last updated" className={styles.truncateLastUpdated}>
              Last updated
            </Truncate>
          )
        },
        width: 'auto',
        field: 'lastUpdated',
        align: 'end',
        sortBy: 'datetime',
        renderCell: row => {
          if (row.lastUpdated) {
            const date = new Date(row.lastUpdated)
            return (
              <Truncate inline title={date.toLocaleDateString()} className={styles.truncateLastUpdated}>
                <RelativeTime date={date} tense="past" data-testid={`${row.id}-relative-time`} />
              </Truncate>
            )
          }
        },
      }),
    )

    // Modify buttons column
    if (crudUrls?.editUrls) {
      columns.push(
        columnHelper.column({
          id: 'actions',
          width: 'auto',
          align: 'end',
          header: () => <span className="sr-only">Actions</span>,
          renderCell: row => {
            const editButton = row.editUrl && (
              <div>
                {tableActionProps && !tableActionProps.useDialog ? (
                  // eslint-disable-next-line primer-react/a11y-remove-disable-tooltip
                  <IconButton
                    unsafeDisableTooltip
                    aria-label={`Edit ${row.displayName}`}
                    title={`Edit ${row.displayName}`}
                    icon={PencilIcon}
                    variant="invisible"
                    className="mr-1"
                    data-testid={`${row.id}-edit`}
                    href={row.editUrl}
                    as="a"
                  />
                ) : (
                  // eslint-disable-next-line primer-react/a11y-remove-disable-tooltip
                  <IconButton
                    unsafeDisableTooltip
                    aria-label={`Edit ${row.displayName}`}
                    title={`Edit ${row.displayName}`}
                    icon={PencilIcon}
                    variant="invisible"
                    className="mr-1"
                    data-testid={`${row.id}-edit`}
                    onClick={() => {
                      setIsSaveDialogOpenForRow(true, row.id)
                    }}
                  />
                )}

                {saveDialogStates.get(row.id) && (
                  <FormDialog
                    mode={mode}
                    rowId={row.id}
                    onClose={() => setIsSaveDialogOpenForRow(false, row.id)}
                    tableDataUpdater={handleUpdateTableData}
                    formMode={FormMode.update}
                    url={row.editUrl ?? ''}
                    publicKey={tableActionProps?.publicKey}
                    keyId={tableActionProps?.keyId}
                    name={row.name}
                    value={row.value}
                    operations={operations}
                  />
                )}
              </div>
            )
            const additionalFormData: {[key: string]: string} = {}
            if (row.deleteUrl && scope === ItemsScope.CodespaceUser && tableActionProps.keyId) {
              additionalFormData['commit'] = 'Delete'
              additionalFormData['codespaces_user_secret[key_id]'] = tableActionProps.keyId
            }
            const deleteButton = row.deleteUrl && (
              <div>
                {/* eslint-disable-next-line primer-react/a11y-remove-disable-tooltip */}
                <IconButton
                  unsafeDisableTooltip
                  aria-label={`Delete ${row.displayName}`}
                  title={`Delete ${row.displayName}`}
                  icon={TrashIcon}
                  variant="invisible"
                  data-testid={`${row.id}-delete`}
                  onClick={() => {
                    setIsDeleteDialogOpenForRow(true, row.id)
                  }}
                />
                {deleteDialogStates.get(row.id) && (
                  <DeleteDialog
                    url={row.deleteUrl ?? ''}
                    rowId={row.id}
                    setClose={setIsDeleteDialogOpenForRow}
                    mode={mode}
                    tableDataUpdater={handleDeleteTableData}
                    additionalFormData={additionalFormData}
                    name={row.name}
                    operations={operations}
                  />
                )}
              </div>
            )
            return (
              <div className="d-flex">
                {editButton}
                {deleteButton}
              </div>
            )
          },
        }),
      )
    }
  }

  return (
    <div className="mb-5">
      {itemsState.length > 0 && !isPrivateRepoInFreeOrg ? (
        <Table.Container>
          <Table.Title as="h2" id={`${lowerCaseScope}-${mode}s`}>
            <span className={styles.tableTitle}>{tableName}</span>
          </Table.Title>
          <Table.Actions>{tableAction}</Table.Actions>
          <Table.Subtitle id={`repository-${mode}s-subtitle`}>
            {description.text ? <DescriptionElement description={description} /> : undefined}
          </Table.Subtitle>
          <DataTable
            aria-labelledby={`${lowerCaseScope}-${mode}s`}
            aria-describedby={`${lowerCaseScope}-${mode}s-subtitle`}
            initialSortColumn={initialSortColumn}
            data={tableData}
            columns={columns}
          />
        </Table.Container>
      ) : (
        <TableBlankstate
          scope={scope}
          mode={mode}
          description={description}
          tableAction={tableAction}
          isEditableInScope={isEditableInScope}
          isPrivateRepoInFreeOrg={isPrivateRepoInFreeOrg}
        />
      )}
    </div>
  )
}

function generateRowData(
  items: Item[],
  scope: ItemsScope,
  overrides: Item[] | undefined,
  crudUrls: CrudUrls | undefined,
  mode: ListMode,
  _isEditableInScope: boolean,
  environmentUrls: {[environmentName: string]: string} | undefined,
) {
  const result = new Array<RowData>()
  for (const item of items) {
    const tableRow: RowData = {
      id: getItemId(item),
      name: item.name,
      displayName: getDisplayName(item),
      scope,
      lastUpdated: new Date(item.updated_at),
      visibility: item.visibility_description,
      override: overrides && overrides.some(obj => obj.hasOwnProperty('name') && obj.name === item.name),
    }

    if (item.registry_data) {
      tableRow.registryUrl = item.registry_data.url
      tableRow.registryType = item.registry_data.type
    }

    if (crudUrls?.editUrls) {
      tableRow.editUrl = crudUrls.editUrls[item.name]
    }

    if (crudUrls?.deleteUrls) {
      tableRow.deleteUrl = crudUrls.deleteUrls[item.name]
    }

    if (mode === ListMode.variable && item.value) {
      // The REST API returns variable values as plain text (the Rails payload base64-encoded them).
      tableRow.value = item.value
    }

    if (item.environment_name && environmentUrls) {
      tableRow.environmentUrl = environmentUrls[item.environment_name]
      tableRow.environment = item.environment_name
    }

    result.push(tableRow)
  }
  return result
}

function getItemId(item: Item) {
  // Append the environment name to environment secrets to ensure uniqueness
  if (item.environment_name) {
    return `${item.name}-${item.environment_name}`
  }

  return item.name
}

function getDisplayName(item: Item) {
  if (item.registry_data) {
    return item.registry_data.type
  }

  return item.name
}
