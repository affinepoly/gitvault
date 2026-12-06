// Legacy sources (packages/memex/src/client/components/table/): table.tsx (tableRoot with grid lines),
// table-header.tsx + header/header-grid-cell.tsx + header/header-grid-cell-layout.tsx +
// header/table-header-cell.tsx (sticky header, column name, sorted label, column kebab menu),
// header/dummy-table-header-cell.tsx, row-dragger.tsx (row number cell), table-row.tsx, table-cell.tsx,
// cells/base-cell.tsx, cells/label-group.tsx and renderers/{title,assignees,labels,single-select,...}-renderer.tsx.
// CSS modules copied unchanged.
// Changed: a plain semantic table of the REST items (no react-table, virtualisation, cell focus, editing,
// selection, row reordering, column resize or grouping). The column menu keeps the sort entries (client-side
// sort of the loaded items); filter, group, hide and field settings are not ported. Titles and option names
// are plain text (legacy rendered sanitised HTML).
import {ArrowDownIcon, ArrowUpIcon, KebabHorizontalIcon, SortAscIcon, SortDescIcon} from '@primer/octicons-react'
import {ActionList, ActionMenu, IconButton, Token} from '@primer/react'
import {clsx} from 'clsx'
import {useMemo, useState} from 'react'
import {Link} from 'react-router-dom'

import {
  fieldValue,
  fieldValueText,
  itemRepo,
  itemTitle,
  sortItems,
  type ItemLabel,
  type ProjectField,
  type ProjectItem,
  type SelectOption,
} from '../../../../api/projects'
import type {SimpleUser} from '../../../../api/issues'
import {LabelToken} from '../../../label-token/LabelToken'
import {SingleSelectToken} from '../../../shared-single-select-components/SingleSelectToken'
import {isColorName} from '../../../use-named-color/use-named-color'
import {UserAvatar} from '../../../../shell/UserAvatar'
import {ItemStateForTitle} from '../item-state'
import baseCellStyles from './cells/base-cell.module.css'
import labelGroupStyles from './cells/label-group.module.css'
import dummyStyles from './header/dummy-table-header-cell.module.css'
import gridCellStyles from './header/header-grid-cell.module.css'
import gridLayoutStyles from './header/header-grid-cell-layout.module.css'
import headerCellStyles from './header/table-header-cell.module.css'
import titleStyles from './renderers/title-renderer.module.css'
import rowDraggerStyles from './row-dragger.module.css'
import cellStyles from './table-cell.module.css'
import headerStyles from './table-header.module.css'
import rowStyles from './table-row.module.css'
import tableStyles from './table.module.css'

/** Legacy `SINGLE_TABLE_ROW_HEIGHT`, `ROW_DRAG_HANDLE_WIDTH`, `DEFAULT_TITLE_COLUMN_WIDTH`, `DEFAULT_COLUMN_WIDTH`. */
const ROW_HEIGHT = 37
const ROW_NUMBER_WIDTH = 60
const TITLE_WIDTH = 650
const COLUMN_WIDTH = 200

type Sort = {fieldId: number; direction: 'asc' | 'desc'} | null

export interface TableProps {
  items: ProjectItem[]
  fields: ProjectField[]
  routeFor: (item: ProjectItem) => string | null
  id?: string
}

export function Table({items, fields, routeFor, id}: TableProps) {
  const [sort, setSort] = useState<Sort>(null)
  const rows = useMemo(
    () => (sort ? sortItems(items, fields.find(f => f.id === sort.fieldId), sort.direction) : items),
    [items, fields, sort],
  )
  const width = (f: ProjectField) => (f.data_type === 'title' ? TITLE_WIDTH : COLUMN_WIDTH)
  const totalWidth = ROW_NUMBER_WIDTH + fields.reduce((n, f) => n + width(f), 0)

  return (
    <div
      className={clsx(tableStyles.tableRoot, tableStyles.gridLines)}
      // The grid lines (a 1px line every 37px) are aligned with the row borders below the 34px header.
      style={{'--table-cell-height': `${ROW_HEIGHT}px`, backgroundPositionY: '4px'} as React.CSSProperties}
      id={id}
    >
      <div className={tableStyles.tableBodyContainer} style={{overflowX: 'auto'}}>
        <table role="grid" aria-rowcount={rows.length + 1} style={{borderCollapse: 'collapse', width: totalWidth, tableLayout: 'fixed', display: 'block'}}>
          <thead className={headerStyles.Box} style={{display: 'block'}}>
            <tr className={clsx(headerStyles.Box_1)} style={{display: 'flex', height: ROW_HEIGHT - 3}}>
              <th
                className={clsx(gridCellStyles.Box, gridCellStyles.readonly, headerCellStyles.Box)}
                style={{width: ROW_NUMBER_WIDTH, minWidth: ROW_NUMBER_WIDTH, borderLeft: 0}}
                aria-label="Row number"
              >
                <div className={clsx(gridLayoutStyles.Box, dummyStyles.HeaderGridCellLayout)} />
              </th>
              {fields.map(field => (
                <HeaderCell
                  key={field.id}
                  field={field}
                  width={width(field)}
                  sort={sort?.fieldId === field.id ? sort.direction : null}
                  onSort={direction => setSort(direction ? {fieldId: field.id, direction} : null)}
                />
              ))}
            </tr>
          </thead>
          <tbody style={{display: 'block'}}>
            {rows.map((item, index) => (
              <tr key={item.id} className={clsx(rowStyles.StyledTableRow, 'hoverable')} aria-rowindex={index + 2}>
                <td className={cellStyles.StyledTableCell} style={{width: ROW_NUMBER_WIDTH, minWidth: ROW_NUMBER_WIDTH}}>
                  <div className={clsx(baseCellStyles.Box, rowDraggerStyles.BaseCell)}>
                    <span className={rowDraggerStyles.Box}>{index + 1}</span>
                  </div>
                </td>
                {fields.map(field => (
                  <td key={field.id} className={cellStyles.StyledTableCell} style={{width: width(field), minWidth: width(field), maxWidth: width(field)}}>
                    <div className={baseCellStyles.Box}>
                      <CellValue item={item} field={field} route={routeFor(item)} />
                    </div>
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  )
}

function HeaderCell({
  field,
  width,
  sort,
  onSort,
}: {
  field: ProjectField
  width: number
  sort: 'asc' | 'desc' | null
  onSort: (direction: 'asc' | 'desc' | null) => void
}) {
  return (
    <th
      className={clsx(gridCellStyles.Box, gridCellStyles.readonly, headerCellStyles.Box)}
      style={{width, minWidth: width, maxWidth: width}}
      aria-sort={sort === 'asc' ? 'ascending' : sort === 'desc' ? 'descending' : 'none'}
      scope="col"
    >
      <div className={clsx(gridLayoutStyles.Box, headerCellStyles.HeaderGridCellLayout)} style={{paddingLeft: 'var(--base-size-12)', paddingRight: 'var(--base-size-4)', paddingTop: 0, paddingBottom: 0, height: '100%'}}>
        <div style={{display: 'flex', flexGrow: 1, minWidth: 0}}>
          <span className={headerCellStyles.Text}>{field.name}</span>
        </div>
        <div className={headerCellStyles.Box_2}>
          {sort ? (
            <IconButton
              icon={sort === 'asc' ? ArrowUpIcon : ArrowDownIcon}
              variant="invisible"
              size="small"
              aria-label={`Sorted ${sort === 'asc' ? 'ascending' : 'descending'} by ${field.name}, click to remove sort`}
              className={headerCellStyles.Button}
              onClick={() => onSort(null)}
            />
          ) : null}
          <ActionMenu>
            <ActionMenu.Anchor>
              <IconButton
                icon={KebabHorizontalIcon}
                variant="invisible"
                size="small"
                aria-label={`${field.name} column options`}
                className={headerCellStyles.IconButton}
              />
            </ActionMenu.Anchor>
            <ActionMenu.Overlay>
              <ActionList>
                <ActionList.Item className={sort === 'asc' ? headerCellStyles.sorted : headerCellStyles.unsorted} onSelect={() => onSort(sort === 'asc' ? null : 'asc')}>
                  <ActionList.LeadingVisual>
                    <SortAscIcon />
                  </ActionList.LeadingVisual>
                  Sort ascending
                </ActionList.Item>
                <ActionList.Item className={sort === 'desc' ? headerCellStyles.sorted : headerCellStyles.unsorted} onSelect={() => onSort(sort === 'desc' ? null : 'desc')}>
                  <ActionList.LeadingVisual>
                    <SortDescIcon />
                  </ActionList.LeadingVisual>
                  Sort descending
                </ActionList.Item>
              </ActionList>
            </ActionMenu.Overlay>
          </ActionMenu>
        </div>
      </div>
    </th>
  )
}

/** Renderers per data type (`renderers/*-renderer.tsx`). */
function CellValue({item, field, route}: {item: ProjectItem; field: ProjectField; route: string | null}) {
  const value = fieldValue(item, field.id)
  switch (field.data_type) {
    case 'title': {
      const repo = itemRepo(item)
      const number = item.content?.number
      return (
        <div className="d-flex flex-items-center" style={{minWidth: 0}}>
          <div className={titleStyles.Box}>
            <ItemStateForTitle item={item} />
          </div>
          <span style={{overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap'}}>
            {route ? (
              <Link to={route} className="fgColor-default">
                {itemTitle(item)}
              </Link>
            ) : (
              itemTitle(item)
            )}
          </span>
          {repo && number ? (
            <div className={titleStyles.Box_1}>
              <span className={titleStyles.Text}>#{number}</span>
            </div>
          ) : null}
        </div>
      )
    }
    case 'assignees': {
      const users = (value as SimpleUser[] | null) ?? []
      return (
        <div className={labelGroupStyles.Box} style={{alignItems: 'center'}}>
          {users.slice(0, 3).map(u => (
            <UserAvatar key={u.id} login={u.login} src={u.avatar_url || undefined} size={20} />
          ))}
          {users.length > 0 ? (
            <span className="ml-1" style={{overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap'}}>
              {users.map(u => u.login).join(', ')}
            </span>
          ) : null}
        </div>
      )
    }
    case 'labels': {
      const labels = (value as ItemLabel[] | null) ?? []
      return (
        <div className={labelGroupStyles.Box}>
          {labels.map(l => (
            <LabelToken key={l.id} text={l.name} fillColor={`#${l.color}`} />
          ))}
        </div>
      )
    }
    case 'single_select': {
      const option = value as SelectOption | null
      return option ? (
        <SingleSelectToken option={{name: option.name.raw, color: isColorName(option.color) ? option.color : 'GRAY'}} />
      ) : null
    }
    case 'repository':
    case 'milestone':
    case 'iteration': {
      const text = fieldValueText(value, field.data_type)
      return text ? <Token text={text} /> : null
    }
    case 'number':
      return <span className="width-full text-right">{fieldValueText(value, 'number')}</span>
    default:
      return <span style={{overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap'}}>{fieldValueText(value, field.data_type)}</span>
  }
}
