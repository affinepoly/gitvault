// Legacy sources (packages/memex/src/client/components/board/): board.tsx (boardContainer / boardView frame),
// columns.tsx (one column per vertical group), column/column-frame.tsx (ColumnFrame), column/column.tsx (column
// header: name, counter, description, drop zone) and column/column-name.tsx (ColorDecorator + name + counter).
// CSS modules copied unchanged.
// Changed: columns come from `groupItemsByField` (src/api/projects.ts) instead of the memex board context;
// read-only: no drag and drop, column menu, add-item button, pagination, swimlanes (horizontal groups), column
// limits or workflow indicators. Names and descriptions are plain text (legacy rendered sanitised HTML).
import {clsx} from 'clsx'

import {NO_VALUE_GROUP, type BoardColumn, type ProjectField, type ProjectItem} from '../../../../api/projects'
import {ColorDecorator} from '../../../shared-single-select-components/ColorDecorator'
import {isColorName} from '../../../use-named-color/use-named-color'
import {AggregateLabels} from '../common/aggregate-labels'
import styles from './Board.module.css'
import {Card, type CardMoveTarget} from './card/card'
import frameStyles from './column/column-frame.module.css'
import nameStyles from './column/column-name.module.css'
import columnStyles from './column/column.module.css'

/** Legacy `COLUMN_PADDING`. */
const COLUMN_PADDING = 8

export interface BoardProps {
  columns: BoardColumn[]
  visibleFields: ProjectField[]
  groupField: ProjectField
  routeFor: (item: ProjectItem) => string | null
  onMove?: (item: ProjectItem, target: CardMoveTarget) => void
  id?: string
}

export function Board({columns, visibleFields, groupField, routeFor, onMove, id}: BoardProps) {
  const moveTargets: CardMoveTarget[] = columns.filter(c => c.id !== NO_VALUE_GROUP).map(c => ({id: c.id, name: c.name}))
  return (
    <div className={styles.boardContainer} id={id}>
      <div className={styles.boardView} role="application" aria-label={`Board grouped by ${groupField.name}`}>
        {columns.map(column => (
          <Column
            key={column.id}
            column={column}
            visibleFields={visibleFields}
            groupFieldId={groupField.id}
            routeFor={routeFor}
            moveTargets={onMove ? moveTargets : undefined}
            onMove={onMove}
          />
        ))}
      </div>
    </div>
  )
}

function Column({
  column,
  visibleFields,
  groupFieldId,
  routeFor,
  moveTargets,
  onMove,
}: {
  column: BoardColumn
  visibleFields: ProjectField[]
  groupFieldId: number
  routeFor: (item: ProjectItem) => string | null
  moveTargets?: CardMoveTarget[]
  onMove?: (item: ProjectItem, target: CardMoveTarget) => void
}) {
  return (
    <div data-board-column={column.name} className={clsx(frameStyles.Box, columnStyles.ColumnFrame)}>
      <div className={frameStyles.Box_1}>
        <div className={columnStyles.Container}>
          <div className={columnStyles.Heading}>
            <div className={columnStyles.ColumnTitleWithWorkflowIndicator}>
              <div className={nameStyles.Box}>
                {column.color ? <ColorDecorator color={isColorName(column.color) ? column.color : 'GRAY'} /> : null}
                <h2 className={nameStyles.Title}>
                  <span className={nameStyles.SanitizedHtml}>{column.name}</span>
                </h2>
                <AggregateLabels aggregates={[]} hideItemsCount={false} itemsCount={column.items.length} counterClassName={nameStyles.AggregateLabels} />
              </div>
            </div>
          </div>
          <div className={columnStyles.ColumnActions} />
        </div>
      </div>
      <div className={columnStyles.SanitizedHtml}>{column.description ?? ''}</div>
      <div
        className={clsx('column-drop-zone', columnStyles.Box_4)}
        style={{paddingTop: `${COLUMN_PADDING}px`, paddingBottom: `${COLUMN_PADDING}px`}}
      >
        {column.items.map(item => (
          <Card
            key={item.id}
            item={item}
            visibleFields={visibleFields}
            groupFieldId={groupFieldId}
            routeFor={routeFor}
            moveTargets={moveTargets}
            currentColumnId={column.id}
            onMove={onMove}
          />
        ))}
      </div>
    </div>
  )
}
