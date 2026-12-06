/**
 * Issue sidebar, after the legacy issue-viewer IssueSidebar.tsx: Assignees, Labels and Milestone
 * sections (issue-metadata EditIssue*Section) and Participants (sections/ParticipantsSection.tsx).
 *
 * The legacy GraphQL item pickers are replaced by Primer SelectPanels over the REST lists; like the
 * legacy pickers, multi-select changes are applied when the panel closes (one `PATCH`).
 * Not ported: Type, Fields, Projects, Relationships, Development and the notifications/options
 * sections (no REST data in the Rust backend).
 */
import { CheckIcon, CommentIcon, DotFillIcon, FileDiffIcon } from '@primer/octicons-react';
import { Button, SelectPanel, type SelectPanelItemInput } from '@primer/react';
import { useRef, useState } from 'react';

import type { Issue, IssueUpdate, Label, Milestone, SimpleUser } from '../../api/issues';
import { GitVaultAvatar } from '../../legacy/gitvault-avatar/GitVaultAvatar';
import { Assignees } from '../../legacy/issue-metadata/Assignees';
import assigneesSectionStyles from '../../legacy/issue-metadata/AssigneesSection.module.css';
import { LabelsList } from '../../legacy/issue-metadata/LabelsList';
import { Milestone as MilestoneRow, ProgressIcon, milestoneProgress } from '../../legacy/issue-metadata/Milestone';
import { ReadonlySectionHeader, Section, SectionHeader } from '../../legacy/issue-metadata/Section';
import sidebarStyles from '../../legacy/issue-viewer/IssueSidebar.module.css';
import participantStyles from '../../legacy/issue-viewer/Participant.module.css';
import participantsStyles from '../../legacy/issue-viewer/ParticipantsSection.module.css';

type Item = SelectPanelItemInput & { id: string };

export type SidebarData = {
  labels: Label[];
  milestones: Milestone[];
  users: SimpleUser[];
};

type Props = {
  issue: Issue;
  data: SidebarData | undefined;
  participants: SimpleUser[];
  viewer: SimpleUser | null;
  canEdit: boolean;
  onUpdate: (patch: IssueUpdate) => Promise<void>;
  labelHref: (name: string) => string;
  milestoneHref: (m: Milestone) => string;
  userHref: (login: string) => string;
  /**
   * Pull requests: the legacy Reviewers section above Assignees (requested reviewers and the
   * latest review state per reviewer; the picker requests or removes review requests).
   */
  /** The new issue page has no participants yet. */
  hideParticipants?: boolean;
  reviewers?: {
    requested: SimpleUser[];
    reviews: Array<{ user: SimpleUser; state: string }>;
    onChange: (logins: string[]) => Promise<void>;
  };
};

const REVIEW_STATE_ICON: Record<string, { icon: React.ElementType; className: string; label: string }> = {
  APPROVED: { icon: CheckIcon, className: 'fgColor-success', label: 'Approved these changes' },
  CHANGES_REQUESTED: { icon: FileDiffIcon, className: 'fgColor-danger', label: 'Requested changes' },
  COMMENTED: { icon: CommentIcon, className: 'fgColor-muted', label: 'Left review comments' },
  PENDING: { icon: DotFillIcon, className: 'fgColor-attention', label: 'Awaiting requested review' },
};

function Picker({
  title,
  sectionTitle,
  items,
  selectedIds,
  multiple,
  readonly,
  onCommit,
}: {
  title: string;
  sectionTitle: string;
  items: Item[];
  selectedIds: string[];
  multiple: boolean;
  readonly: boolean;
  onCommit: (ids: string[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState('');
  const [pending, setPending] = useState<string[]>(selectedIds);
  const anchorRef = useRef<HTMLButtonElement>(null);
  const visible = items.filter((i) => String(i.text ?? '').toLowerCase().includes(filter.toLowerCase()));
  const header = <SectionHeader ref={anchorRef} title={sectionTitle} readonly={readonly} buttonProps={{ onClick: () => openPanel(!open) }} />;

  function openPanel(o: boolean) {
    if (o) setPending(selectedIds);
    if (!o) {
      setFilter('');
      if (multiple && (pending.length !== selectedIds.length || pending.some((id) => !selectedIds.includes(id)))) onCommit(pending);
    }
    setOpen(o);
  }

  if (readonly) return header;
  const common = {
    renderAnchor: null,
    anchorRef,
    title,
    placeholderText: `Filter ${sectionTitle.toLowerCase()}`,
    open,
    onOpenChange: openPanel,
    items: visible,
    filterValue: filter,
    onFilterChange: setFilter,
    overlayProps: { width: 'medium' as const },
  };
  return (
    <>
      {header}
      {multiple ? (
        <SelectPanel {...common} selected={items.filter((i) => pending.includes(i.id))} onSelectedChange={(s: SelectPanelItemInput[]) => setPending(s.map((i) => String(i.id)))} />
      ) : (
        <SelectPanel
          {...common}
          selected={items.find((i) => selectedIds.includes(i.id))}
          onSelectedChange={(s: SelectPanelItemInput | undefined) => {
            onCommit(s ? [String(s.id)] : []);
            setOpen(false);
            setFilter('');
          }}
        />
      )}
    </>
  );
}

const assigneeOf = (u: SimpleUser, userHref: (login: string) => string) => ({
  id: u.id,
  login: u.login,
  avatarUrl: u.avatar_url ?? '',
  profileResourcePath: userHref(u.login),
});

export function IssueSidebar({ issue, data, participants, viewer, canEdit, onUpdate, labelHref, milestoneHref, userHref, reviewers, hideParticipants = false }: Props) {
  const readonly = !canEdit;
  const users = data?.users ?? issue.assignees;
  const labels = data?.labels ?? issue.labels;
  const milestones = data?.milestones ?? (issue.milestone ? [issue.milestone] : []);

  const assigneeItems: Item[] = users.map((u) => ({
    id: u.login,
    text: u.login,
    leadingVisual: () => <GitVaultAvatar src={u.avatar_url ?? ''} size={20} alt="" />,
  }));
  const labelItems: Item[] = labels.map((l) => ({
    id: l.name,
    text: l.name,
    description: l.description ?? undefined,
    descriptionVariant: 'block',
    leadingVisual: () => (
      <span aria-hidden="true" style={{ display: 'inline-block', width: 14, height: 14, borderRadius: '50%', backgroundColor: `#${l.color}`, border: '1px solid var(--borderColor-translucent)' }} />
    ),
  }));
  const milestoneItems: Item[] = milestones.map((m) => ({
    id: String(m.number),
    text: m.title,
    leadingVisual: () => <ProgressIcon progress={milestoneProgress(m) / 100} />,
  }));

  const emptyAssignees = readonly ? (
    'No one assigned'
  ) : (
    <>
      {'No one - '}
      <Button variant="link" onClick={() => viewer && void onUpdate({ assignees: [viewer.login] })} className={assigneesSectionStyles.selfAssignButton}>
        Assign yourself
      </Button>
    </>
  );

  const shownParticipants = participants.slice(0, 10);
  const reviewerRows = reviewers
    ? [
        ...reviewers.requested.map((u) => ({ user: u, state: 'PENDING' })),
        ...reviewers.reviews.filter((r) => !reviewers.requested.some((u) => u.login === r.user.login)),
      ]
    : [];
  return (
    <div className={sidebarStyles.sidebarContent}>
      {reviewers && (
        <Section
          id="sidebar-reviewers-section"
          sectionHeader={
            <Picker
              title="Request up to 15 reviewers"
              sectionTitle="Reviewers"
              items={assigneeItems.filter((i) => i.id !== issue.user?.login)}
              selectedIds={reviewers.requested.map((u) => u.login)}
              multiple
              readonly={readonly}
              onCommit={(ids) => void reviewers.onChange(ids)}
            />
          }
          emptyText={reviewerRows.length > 0 ? undefined : 'No reviews'}
        >
          <ul className="list-style-none">
            {reviewerRows.map(({ user: u, state }) => {
              const s = REVIEW_STATE_ICON[state] ?? REVIEW_STATE_ICON.COMMENTED!;
              const StateIcon = s.icon;
              return (
                <li key={u.login} className="d-flex flex-items-center py-1" style={{ gap: 'var(--base-size-8)' }}>
                  <GitVaultAvatar src={u.avatar_url ?? ''} size={20} alt="" />
                  <a href={userHref(u.login)} className="flex-1 f6 text-bold color-fg-default">
                    {u.login}
                  </a>
                  <span title={s.label} aria-label={s.label} className={s.className}>
                    <StateIcon size={16} />
                  </span>
                </li>
              );
            })}
          </ul>
        </Section>
      )}
      <Section
        id="sidebar-assignees-section"
        sectionHeader={
          <Picker
            title="Assign up to 10 people to this issue"
            sectionTitle="Assignees"
            items={assigneeItems}
            selectedIds={issue.assignees.map((a) => a.login)}
            multiple
            readonly={readonly}
            onCommit={(ids) => void onUpdate({ assignees: ids })}
          />
        }
        emptyText={issue.assignees.length > 0 ? undefined : emptyAssignees}
      >
        <Assignees assignees={issue.assignees.map((a) => assigneeOf(a, userHref))} testId="issue-assignees" />
      </Section>
      <Section
        id="sidebar-labels-section"
        sectionHeader={
          <Picker
            title="Apply labels to this issue"
            sectionTitle="Labels"
            items={labelItems}
            selectedIds={issue.labels.map((l) => l.name)}
            multiple
            readonly={readonly}
            onCommit={(ids) => void onUpdate({ labels: ids })}
          />
        }
        emptyText={issue.labels.length > 0 ? undefined : 'No labels'}
      >
        <LabelsList labels={issue.labels} labelHref={labelHref} testId="issue-labels" />
      </Section>
      <Section
        id="sidebar-milestones-section"
        sectionHeader={
          <Picker
            title="Set milestone"
            sectionTitle="Milestone"
            items={milestoneItems}
            selectedIds={issue.milestone ? [String(issue.milestone.number)] : []}
            multiple={false}
            readonly={readonly}
            onCommit={(ids) => void onUpdate({ milestone: ids[0] ? Number(ids[0]) : null })}
          />
        }
        emptyText={issue.milestone ? undefined : 'No milestone'}
      >
        {issue.milestone && (
          <MilestoneRow
            milestone={{
              id: issue.milestone.id,
              title: issue.milestone.title,
              url: milestoneHref(issue.milestone),
              closed: issue.milestone.state === 'closed',
              closedAt: issue.milestone.closed_at,
              dueOn: issue.milestone.due_on,
              progressPercentage: milestoneProgress(issue.milestone),
            }}
          />
        )}
      </Section>
      {!hideParticipants && (
      <Section sectionHeader={<ReadonlySectionHeader title="Participants" />} emptyText={participants.length ? undefined : 'No participants'} hideDivider>
        <div data-testid="sidebar-participants-section" className={participantsStyles.participantsContainer}>
          <div className={participantsStyles.participantsListContainer}>
            {shownParticipants.map((p) => (
              <a key={p.login} href={userHref(p.login)} aria-label={`@${p.login}`}>
                <GitVaultAvatar src={p.avatar_url ?? ''} size={20} alt={`@${p.login}`} className={participantStyles.GitVaultAvatar} />
              </a>
            ))}
          </div>
          {participants.length > shownParticipants.length && (
            <span className={participantsStyles.showMoreButton}>+{participants.length - shownParticipants.length}</span>
          )}
        </div>
      </Section>
      )}
    </div>
  );
}

