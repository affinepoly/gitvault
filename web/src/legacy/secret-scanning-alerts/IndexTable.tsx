// Ported from /work/frontend/packages/secret-scanning-alerts/components/index/IndexTable.tsx.
// Changed: no row checkboxes / batch dismissal (no bulk endpoint); the Validity, Closed as and Sort menus
// keep the legacy look with options built in the view (FilterMenu → ActionMenu); Secret type uses the types
// of the loaded alerts; the Provider and Bypassed menus are dropped (no REST filter). Navigation through
// react-router; the secret preview only shows what the API returns (always hidden here).
import { clsx } from 'clsx';
import { ActionList, ActionMenu, Button, Label, Link, Truncate } from '@primer/react';
import { CheckIcon, ShieldCheckIcon, ShieldIcon, TriangleDownIcon } from '@primer/octicons-react';
import { useState } from 'react';
import { Link as RouterLink, useNavigate } from 'react-router-dom';

import { Ago } from '../ago/Ago';
import { UserAvatar } from '../../shell/UserAvatar';
import { resolutionText, verificationStatusActive } from './helper';
import { type Alert, type FilterOption, ResolutionType } from './types';
import styles from './IndexTable.module.css';

export type IndexTableMenus = {
  closedAs: FilterOption[];
  validity: FilterOption[];
  secretType: FilterOption[];
  sort: FilterOption[];
};

export function IndexTable({
  alerts,
  openCount,
  closedCount,
  isOpen,
  openQuery,
  closedQuery,
  defaultQuery,
  isDefaultQuery,
  menus,
  alertPath,
  listPath,
}: {
  alerts: Alert[];
  openCount: number;
  closedCount: number;
  isOpen: boolean;
  openQuery: string;
  closedQuery: string;
  defaultQuery: string;
  isDefaultQuery: boolean;
  menus: IndexTableMenus;
  alertPath: (n: number) => string;
  listPath: (query: string) => string;
}) {
  return (
    <div className="d-flex flex-column mt-3 border rounded-2" data-testid={'index-alerts-table'}>
      <div className={clsx('d-flex flex-justify-between flex-items-center flex-wrap py-2 px-3 bgColor-muted', styles.TableHeader)} data-testid="index-table-header">
        <div className="d-flex flex-items-center">
          <IndexTableHeaderOpenClosed openCount={openCount} closedCount={closedCount} isOpen={isOpen} openQuery={openQuery} closedQuery={closedQuery} listPath={listPath} />
        </div>
        <div className="d-flex flex-wrap">
          {!isOpen && <FilterMenu options={menus.closedAs} menuLabel="Closed as" menuAriaLabel="Select closed as option" listPath={listPath} />}
          <FilterMenu options={menus.validity} menuLabel="Validity" menuAriaLabel="Select validity option" listPath={listPath} />
          <FilterMenu options={menus.secretType} menuLabel="Secret type" menuAriaLabel="Select secret type option" listPath={listPath} />
          <FilterMenu options={menus.sort} menuLabel="Sort" menuAriaLabel="Select sort option" listPath={listPath} />
        </div>
      </div>
      {alerts.length === 0 ? (
        <div className="p-3 border-top" data-testid={'index-alerts-table-row'}>
          <div className="d-flex flex-column flex-items-center py-6 text-center">
            <ShieldCheckIcon size={24} className="fgColor-muted mb-2" />
            <h3 className="h4 mb-1">No secrets found.</h3>
            <p className="fgColor-muted mb-0">
              {isDefaultQuery ? (
                "Your repository doesn't have any unresolved secrets."
              ) : (
                <>
                  {'Try '}
                  <Link as={RouterLink} inline to={listPath(defaultQuery)}>
                    clearing filters
                  </Link>
                  {" to view all of this repository's secret alerts."}
                </>
              )}
            </p>
          </div>
        </div>
      ) : (
        alerts.map((alert) => <IndexTableRow key={alert.number} alert={alert} href={alertPath(alert.number)} />)
      )}
    </div>
  );
}

function IndexTableRow({ alert, href }: { alert: Alert; href: string }) {
  let label = `Alert ${alert.number} with secret type ${alert.label}`;
  if (verificationStatusActive(alert.validity)) {
    label = `Active ${label}`;
  }

  return (
    <div className="p-3 border-top" data-testid={`index-table-row-alert-${alert.number}`}>
      <div className="d-flex flex-items-center flex-wrap flex-justify-between">
        <div className="d-flex flex-items-center flex-wrap">
          <AlertIcon alert={alert} />
          <Link as={RouterLink} to={href} muted aria-label={label} className={styles.Link}>
            {alert.label}
          </Link>
          <TokenLiteral alert={alert} />
          {verificationStatusActive(alert.validity) && <Label className="ml-2">Active</Label>}
          {alert.publicly_leaked && (
            <Label variant="danger" className="ml-2">
              Public leak
            </Label>
          )}
          {alert.push_protection_bypassed && (
            <Label variant="secondary" className="ml-2">
              Bypassed
            </Label>
          )}
        </div>
        {alert.assignee && <UserAvatar login={alert.assignee.login} src={alert.assignee.avatarUrl} size={20} />}
      </div>
      <div className="d-flex ml-4">
        <div className="mr-1">
          <span className="fgColor-muted">{getAlertDescription(alert)}</span>
          {alert.resolution && alert.resolution !== ResolutionType.Reopened && <span className="ml-1 fgColor-muted text-bold">{resolutionText(alert.resolution)}</span>}
          <Ago className={styles.alertUpdatedTime} timestamp={getAlertUpdatedTime(alert)} />
        </div>
        <AlertLocationDescription alert={alert} />
      </div>
    </div>
  );
}

function IndexTableHeaderOpenClosed({
  openCount,
  closedCount,
  isOpen,
  openQuery,
  closedQuery,
  listPath,
}: {
  openCount: number;
  closedCount: number;
  isOpen: boolean;
  openQuery: string;
  closedQuery: string;
  listPath: (query: string) => string;
}) {
  const navigate = useNavigate();
  return (
    <div style={{ gap: 'var(--base-size-4)' }} className="d-flex flex-items-center">
      <Button variant="invisible" className={clsx(isOpen ? ['fgColor-default', 'text-bold'] : ['fgColor-muted'])} onClick={() => navigate(listPath(openQuery))} aria-current={isOpen}>
        <ShieldIcon className="mr-2" />
        {openCount} Open
      </Button>
      <Button variant="invisible" className={clsx(!isOpen ? ['fgColor-default', 'text-bold'] : ['fgColor-muted'])} onClick={() => navigate(listPath(closedQuery))} aria-current={!isOpen}>
        <ShieldCheckIcon className="mr-2" />
        {closedCount} Closed
      </Button>
    </div>
  );
}

/** Legacy FilterMenu / SortFilter: an invisible trigger with a check-marked option list. */
function FilterMenu({ options, menuLabel, menuAriaLabel, listPath }: { options: FilterOption[]; menuLabel: string; menuAriaLabel: string; listPath: (q: string) => string }) {
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  return (
    <ActionMenu open={open} onOpenChange={setOpen}>
      <ActionMenu.Anchor>
        <Button variant="invisible" aria-label={menuAriaLabel} className="fgColor-muted" trailingAction={TriangleDownIcon}>
          {menuLabel}
        </Button>
      </ActionMenu.Anchor>
      <ActionMenu.Overlay align="end">
        <ActionList showDividers aria-label={menuAriaLabel}>
          {options.length === 0 && <ActionList.Item disabled>No options</ActionList.Item>}
          {options.map((o) => (
            <ActionList.Item
              key={o.label}
              onSelect={() => navigate(listPath(o.query))}
              role="menuitemcheckbox"
              aria-checked={o.checked}
              className={clsx('text-semibold', o.checked ? 'fgColor-default' : 'fgColor-accent')}
            >
              <ActionList.LeadingVisual>{o.checked ? <CheckIcon /> : null}</ActionList.LeadingVisual>
              {o.label}
            </ActionList.Item>
          ))}
        </ActionList>
      </ActionMenu.Overlay>
    </ActionMenu>
  );
}

function AlertIcon({ alert }: { alert: Alert }) {
  const Icon = alert.is_closed ? ShieldCheckIcon : ShieldIcon;
  return <Icon className="fgColor-muted mr-2" />;
}

function TokenLiteral({ alert }: { alert: Alert }) {
  const secretPreview = alert.raw_secret ?? 'No preview';
  return (
    <div className="ml-2 bgColor-muted rounded-2">
      <Truncate title={secretPreview} className={styles.maxWidth225}>
        <span className={clsx('px-1 f5', styles.Text)}>{secretPreview}</span>
      </Truncate>
    </div>
  );
}

function AlertLocationDescription({ alert }: { alert: Alert }) {
  if (alert.first_location_description) {
    return <span className="fgColor-muted">&bull; {alert.first_location_description}</span>;
  }
  return null;
}

function getAlertDescription(alert: Alert) {
  return `#${alert.number}${alert.is_closed ? ' closed as' : ' opened'}`;
}

function getAlertUpdatedTime(alert: Alert) {
  if (alert.is_closed && alert.resolved_at) {
    return new Date(alert.resolved_at);
  }
  return new Date(alert.created_at);
}
