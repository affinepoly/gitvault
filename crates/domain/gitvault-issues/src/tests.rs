use gitvault_authz::RepoRole;

use crate::ids::*;
use crate::issue::{transition_permitted, strip_spammy_unicode};
use crate::milestone::DueOn;
use crate::permissions::{can, can_manage_labels, locked_for};
use crate::sub_issue::MAXIMUM_HEIGHT_MESSAGE;
use crate::*;

fn r1() -> RepoId { RepoId::new(1).unwrap() }
fn r2() -> RepoId { RepoId::new(2).unwrap() }
const ALICE: UserId = UserId(10);
const BOB: UserId = UserId(11);

async fn issue(s: &MemIssueStore, title: &str) -> Issue {
    s.create_issue(NewIssue::new(r1(), ALICE, title), ASSIGNEE_LIMIT).await.unwrap()
}

#[tokio::test]
async fn issues_and_prs_share_one_sequence() {
    let s = MemIssueStore::new();
    assert_eq!(issue(&s, "a").await.number, IssueNumber(1));
    // a pull request allocating directly
    assert_eq!(s.allocate_number(r1()).await.unwrap(), IssueNumber(2));
    let mut pr = NewIssue::new(r1(), ALICE, "pr");
    pr.kind = IssueKind::PullRequest(PullRequestId(5));
    assert_eq!(s.create_issue(pr, ASSIGNEE_LIMIT).await.unwrap().number, IssueNumber(3));
    assert_eq!(issue(&s, "b").await.number, IssueNumber(4));
    // other repos have their own sequence
    let other = s.create_issue(NewIssue::new(r2(), ALICE, "x"), 10).await.unwrap();
    assert_eq!(other.number, IssueNumber(1));
}

#[tokio::test]
async fn explicit_numbers_raise_sequence_or_fall_back() {
    let s = MemIssueStore::new();
    let mut n = NewIssue::new(r1(), ALICE, "imported");
    n.number = Some(IssueNumber(7));
    assert_eq!(s.create_issue(n.clone(), 10).await.unwrap().number, IssueNumber(7));
    assert_eq!(s.current_number(r1()).await.unwrap(), 7);
    // taken: falls back to next
    assert_eq!(s.create_issue(n.clone(), 10).await.unwrap().number, IssueNumber(8));
    n.number = Some(IssueNumber(0));
    assert_eq!(s.create_issue(n.clone(), 10).await.unwrap().number, IssueNumber(9));
    // lower free number does not lower the sequence
    n.number = Some(IssueNumber(3));
    assert_eq!(s.create_issue(n, 10).await.unwrap().number, IssueNumber(3));
    assert_eq!(s.current_number(r1()).await.unwrap(), 9);
}

#[test]
fn title_body_label_assignee_limits() {
    let mut n = NewIssue::new(r1(), ALICE, "  ");
    let e = n.validate(10).unwrap_err();
    assert_eq!(e.validation()[0], ValidationError::new("title", "can't be blank"));
    assert_eq!(e.kind(), gitvault_core::ErrorKind::Client);
    n.title = "x".repeat(1025);
    assert_eq!(n.validate(10).unwrap_err().validation()[0].message, "is too long (maximum is 256 characters)");
    n.title = "é".repeat(512); // 1024 bytes
    assert!(n.validate(10).is_ok());
    n.body = Some("a".repeat(BODY_CHAR_LIMIT + 1));
    assert_eq!(n.validate(10).unwrap_err().validation()[0].message, "is too long (maximum is 65536 characters)");
    assert!(Issue::validate_edit(None, n.body.as_deref()).is_ok());
    n.body = Some("a".repeat(BODY_BYTESIZE_LIMIT + 1));
    assert!(Issue::validate_edit(None, n.body.as_deref()).is_err());
    n.body = None;
    n.labels = (0..101).map(LabelId).collect();
    assert_eq!(n.validate(10).unwrap_err().validation()[0].message, "can have a maximum of 100 labels");
    n.labels.clear();
    n.assignees = (0..11).map(UserId).collect();
    assert_eq!(n.validate(10).unwrap_err().validation()[0].message, "You may not add more than 10 assignee(s)");
}

#[tokio::test]
async fn close_reopen_and_state_reasons() {
    let s = MemIssueStore::new();
    let mut i = issue(&s, "a").await;
    assert!(i.close(BOB, Some(StateReason::NotPlanned)).unwrap());
    assert_eq!(i.effective_state_reason(), Some(StateReason::NotPlanned));
    assert!(i.is_unplanned());
    assert!(!i.close(BOB, Some(StateReason::NotPlanned)).unwrap());
    assert!(i.close(BOB, Some(StateReason::Completed)).unwrap());
    assert_eq!(i.state_reason, None);
    assert_eq!(i.effective_state_reason(), Some(StateReason::Completed));
    assert!(i.close(BOB, Some(StateReason::NotPlanned)).unwrap());
    // not_planned -> open without reason is not permitted
    let e = i.open_with(None).unwrap_err();
    assert_eq!(e.validation()[0].message, "Cannot transition to this state");
    assert!(i.reopen().unwrap());
    assert_eq!(i.state_reason, Some(StateReason::Reopened));
    // reopened -> closed completed
    assert!(i.close(ALICE, None).unwrap());
    s.save_issue(&i).await.unwrap();
    assert_eq!(s.issue(r1(), i.number).await.unwrap().unwrap().state, IssueState::Closed);

    assert!(!transition_permitted(IssueState::Closed, Some(StateReason::Reopened), IssueState::Closed, None));
    assert!(transition_permitted(IssueState::Closed, None, IssueState::Open, None));
}

#[test]
fn pull_requests_have_no_state_reason() {
    let mut i = Issue {
        id: IssueId(1), repo: r1(), number: IssueNumber(1), kind: IssueKind::PullRequest(PullRequestId(1)),
        author: ALICE, title: "t".into(), body: None, state: IssueState::Open, state_reason: None,
        closed_by: None, locked: false, lock_reason: None, labels: vec![], assignees: vec![], milestone: None,
        created_at: 0, updated_at: 0, closed_at: None, comments: 0,
    };
    i.close(ALICE, Some(StateReason::NotPlanned)).unwrap();
    assert_eq!(i.state_reason, None);
    assert_eq!(i.effective_state_reason(), None);
    i.reopen().unwrap();
    assert_eq!(i.state_reason, None);
}

#[tokio::test]
async fn locking() {
    let s = MemIssueStore::new();
    let mut i = issue(&s, "a").await;
    assert!(i.lock(Some("Too Heated")).unwrap());
    assert_eq!(i.lock_reason, Some(LockReason::TooHeated));
    assert!(!i.lock(None).unwrap());
    assert!(i.lock(Some("bored")).is_err());
    assert!(locked_for(&Access::new(BOB, Some(RepoRole::Triage)), &i));
    assert!(!locked_for(&Access::new(BOB, Some(RepoRole::TriagePlus)), &i));
    assert!(i.unlock());
    assert!(!i.unlock());
}

#[tokio::test]
async fn permissions_by_role_and_authorship() {
    let s = MemIssueStore::new();
    let mut i = issue(&s, "a").await;
    let author = Access::new(ALICE, None);
    let reader = Access::new(BOB, Some(RepoRole::Read));
    let triage = Access::new(BOB, Some(RepoRole::Triage));
    let tplus = Access::new(BOB, Some(RepoRole::TriagePlus));
    let write = Access::new(BOB, Some(RepoRole::Write));
    let admin = Access::new(BOB, Some(RepoRole::Admin));

    assert!(can(&author, IssueAction::Close, &i));
    assert!(!can(&reader, IssueAction::Close, &i));
    assert!(can(&triage, IssueAction::Close, &i));
    assert!(can(&author, IssueAction::EditTitleBody, &i));
    assert!(!can(&triage, IssueAction::EditTitleBody, &i));
    assert!(can(&tplus, IssueAction::EditTitleBody, &i));
    assert!(can(&triage, IssueAction::AddLabel, &i));
    assert!(!can(&author, IssueAction::AddLabel, &i));
    assert!(!can(&triage, IssueAction::Lock, &i));
    assert!(can(&tplus, IssueAction::Lock, &i));
    assert!(!can(&write, IssueAction::Delete, &i));
    assert!(can(&admin, IssueAction::Delete, &i));
    assert!(!can(&tplus, IssueAction::Pin, &i));
    assert!(can(&write, IssueAction::Pin, &i));

    // closed by someone else: author may no longer change the close, writers may
    i.close(UserId(99), None).unwrap();
    assert!(!can(&author, IssueAction::Close, &i));
    assert!(!can(&triage, IssueAction::Close, &i));
    assert!(can(&write, IssueAction::Close, &i));
    assert!(can(&author, IssueAction::Reopen, &i));
    assert!(can(&triage, IssueAction::Reopen, &i));
    assert!(!can(&reader, IssueAction::Reopen, &i));

    assert!(!can_manage_labels(Some(RepoRole::Triage)));
    assert!(can_manage_labels(Some(RepoRole::TriagePlus)));
}

#[tokio::test]
async fn labels_rules_and_case_insensitive_uniqueness() {
    let s = MemIssueStore::new();
    let defaults = s.create_default_labels(r1()).await.unwrap();
    assert_eq!(defaults.len(), 10);
    assert!(defaults[0].is_default());
    assert!(s.create_default_labels(r1()).await.unwrap().is_empty());

    let e = s.create_label(r1(), LabelSpec::new("BUG", Some("fff"), None)).await.unwrap_err();
    assert_eq!(e.validation()[0], ValidationError::new("name", "has already been taken"));

    let l = s.create_label(r1(), LabelSpec::new("\u{00A0} needs\ntriage ", Some("#abc"), None)).await.unwrap();
    assert_eq!(l.name, "needs triage");
    assert_eq!(l.color, "aabbcc");
    assert_eq!(s.label_by_name(r1(), "NEEDS TRIAGE").await.unwrap().unwrap().id, l.id);
    // renaming to a case variant of itself is fine
    s.update_label(l.id, LabelSpec::new("Needs Triage", Some("aabbcc"), None)).await.unwrap();

    let bad = |n: &str, c: Option<&str>| LabelSpec::new(n, c, None).normalize_and_validate(true).unwrap_err();
    assert_eq!(bad("a,b", None).validation()[0].message, "is invalid");
    assert_eq!(bad("x", Some("zzzzzz")).validation()[0], ValidationError::new("color", "is invalid"));
    assert_eq!(bad(&"x".repeat(51), None).validation()[0].message, "is too long (maximum is 50 characters)");
    assert_eq!(bad("🐛", None).validation()[0].message, "must contain more than native emoji");
    assert_eq!(bad("a\u{200B}b", None).validation()[0].message, "is invalid");
    assert!(LabelSpec::new("🐛 bug2", None, None).normalize_and_validate(true).is_ok());

    // label limit and cleanup on delete
    let mut i = issue(&s, "a").await;
    i.set_labels(vec![l.id, l.id]).unwrap();
    assert_eq!(i.labels, vec![l.id]);
    s.save_issue(&i).await.unwrap();
    s.delete_label(l.id).await.unwrap();
    assert!(s.issue_by_id(i.id).await.unwrap().unwrap().labels.is_empty());
    // labels from another repo are rejected
    let foreign = s.create_label(r2(), LabelSpec::new("x", None, None)).await.unwrap();
    i.labels = vec![foreign.id];
    assert!(s.save_issue(&i).await.is_err());
}

#[tokio::test]
async fn milestones_numbering_counts_and_validation() {
    let s = MemIssueStore::new();
    let m1 = s.create_milestone(r1(), MilestoneSpec::new("v1"), ALICE).await.unwrap();
    let m2 = s.create_milestone(r1(), MilestoneSpec::new("V1"), ALICE).await.unwrap(); // case-sensitive
    assert_eq!((m1.number, m2.number, m1.state), (1, 2, MilestoneState::Open));
    // milestone numbers do not consume issue numbers
    assert_eq!(issue(&s, "a").await.number, IssueNumber(1));
    assert!(s.create_milestone(r1(), MilestoneSpec::new("v1"), ALICE).await.is_err());

    let mut spec = MilestoneSpec::new("v3");
    spec.due_on = Some(DueOn { year: 3000, month: 1, day: 1 });
    assert_eq!(spec.validate().unwrap_err().validation()[0].message, "must be between year 1900 and 2999");

    let mut a = issue(&s, "b").await;
    a.milestone = Some(m1.id);
    s.save_issue(&a).await.unwrap();
    let mut b = issue(&s, "c").await;
    b.milestone = Some(m1.id);
    b.close(ALICE, None).unwrap();
    s.save_issue(&b).await.unwrap();
    let m = s.milestone(r1(), 1).await.unwrap().unwrap();
    assert_eq!((m.open_issues, m.closed_issues), (1, 1));
    assert_eq!(m.progress_percentage(), 50.0);
    s.delete_milestone(m1.id).await.unwrap();
    assert_eq!(s.issue_by_id(a.id).await.unwrap().unwrap().milestone, None);
}

#[tokio::test]
async fn pinning_limit() {
    let s = MemIssueStore::new();
    let mut ids = vec![];
    for t in ["a", "b", "c", "d"] {
        ids.push(issue(&s, t).await.id);
    }
    for id in &ids[..3] {
        assert!(s.pin(*id).await.unwrap());
    }
    assert!(!s.pin(ids[0]).await.unwrap());
    assert!(!s.pin(ids[3]).await.unwrap());
    assert!(s.unpin(ids[0]).await.unwrap());
    assert!(s.pin(ids[3]).await.unwrap());
    assert_eq!(s.pinned(r1()).await.unwrap(), vec![ids[1], ids[2], ids[3]]);
}

#[tokio::test]
async fn sub_issue_rules() {
    let s = MemIssueStore::new();
    let mut ids = vec![];
    for n in 0..10 {
        ids.push(issue(&s, &format!("i{n}")).await.id);
    }
    s.add_sub_issue(ids[0], ids[1]).await.unwrap();
    let msg = |e: IssueError| e.validation().iter().map(|v| v.message.clone()).collect::<Vec<_>>();
    assert!(msg(s.add_sub_issue(ids[0], ids[0]).await.unwrap_err()).contains(&"cannot be the same as the parent issue".into()));
    assert!(msg(s.add_sub_issue(ids[2], ids[1]).await.unwrap_err()).contains(&"may only have one parent".into()));
    assert!(msg(s.add_sub_issue(ids[1], ids[0]).await.unwrap_err()).contains(&"may not create a circular dependency".into()));
    // chain 0 -> 1 -> ... -> 7 is height 7; one more layer fails
    for w in 1..7 {
        s.add_sub_issue(ids[w], ids[w + 1]).await.unwrap();
    }
    assert_eq!(s.sub_issue_graph().await.unwrap().height(ids[0]), 7);
    let e = s.add_sub_issue(ids[7], ids[8]).await.unwrap_err();
    assert_eq!(msg(e), vec![MAXIMUM_HEIGHT_MESSAGE.to_string()]);
    // breadth
    let mut g = SubIssueGraph::default();
    for c in 0..100 {
        g.add(IssueId(1), IssueId(1000 + c));
    }
    let e = g.check_add(IssueId(1), IssueId(5000), false, false).unwrap_err();
    assert_eq!(e.validation()[0].message, "cannot have more than 100 sub-issues");
    let e = g.check_add(IssueId(2), IssueId(3), false, true).unwrap_err();
    assert_eq!(e.validation()[0], ValidationError::new("sub_issue", "may only be an issue"));
}

#[test]
fn strips_spammy_combining_marks() {
    assert_eq!(strip_spammy_unicode("a\u{301}\u{301}\u{301}\u{301}b"), "ab");
    assert_eq!(strip_spammy_unicode("e\u{301}"), "e\u{301}");
}

#[tokio::test]
async fn timestamps_and_comment_counter() {
    let s = MemIssueStore::new();
    s.set_now(Some(1_000));
    let mut i = issue(&s, "a").await;
    assert_eq!((i.created_at, i.updated_at, i.closed_at, i.comments), (1_000, 1_000, None, 0));

    // A save that changes nothing leaves updated_at alone.
    s.set_now(Some(2_000));
    s.save_issue(&i).await.unwrap();
    assert_eq!(s.issue_by_id(i.id).await.unwrap().unwrap().updated_at, 1_000);

    // Close: closed_at and updated_at; callers cannot forge either.
    i.close(ALICE, None).unwrap();
    i.closed_at = Some(5);
    i.created_at = 7;
    s.save_issue(&i).await.unwrap();
    let stored = s.issue_by_id(i.id).await.unwrap().unwrap();
    assert_eq!((stored.created_at, stored.updated_at, stored.closed_at), (1_000, 2_000, Some(2_000)));

    // Still closed: closed_at kept (`closed_at ||= now`).
    s.set_now(Some(3_000));
    let mut again = stored.clone();
    again.title = "b".into();
    s.save_issue(&again).await.unwrap();
    let stored = s.issue_by_id(i.id).await.unwrap().unwrap();
    assert_eq!((stored.updated_at, stored.closed_at), (3_000, Some(2_000)));

    // Reopen clears it.
    let mut open = stored.clone();
    open.reopen().unwrap();
    s.save_issue(&open).await.unwrap();
    assert_eq!(s.issue_by_id(i.id).await.unwrap().unwrap().closed_at, None);

    // The counter: bumps updated_at only when it changes; saves keep it.
    s.set_now(Some(4_000));
    s.update_comment_count(i.id, 2).await.unwrap();
    let stored = s.issue_by_id(i.id).await.unwrap().unwrap();
    assert_eq!((stored.comments, stored.updated_at), (2, 4_000));
    s.set_now(Some(5_000));
    s.update_comment_count(i.id, 2).await.unwrap();
    assert_eq!(s.issue_by_id(i.id).await.unwrap().unwrap().updated_at, 4_000);
    let mut stale = stored.clone();
    stale.comments = 0;
    stale.title = "c".into();
    s.save_issue(&stale).await.unwrap();
    assert_eq!(s.issue_by_id(i.id).await.unwrap().unwrap().comments, 2);
    assert!(s.update_comment_count(IssueId(999), 1).await.is_err());
}
