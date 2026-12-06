use crate::association::*;
use crate::comment::*;
use crate::cursor;
use crate::error::TimelineError;
use crate::event::*;
use crate::ids::*;
use crate::memory::*;
use crate::ports::*;
use crate::reaction::*;
use crate::service;
use crate::timeline::*;

fn repo() -> RepoId {
    RepoId::new(1).unwrap()
}
const ISSUE: IssueId = IssueId(10);

fn new_comment(body: &str, at: i64) -> NewComment {
    NewComment { issue_id: ISSUE, repo_id: repo(), user_id: UserId(5), body: body.into(), at: Timestamp(at) }
}

fn ev(ty: EventType, at: i64, actor: u64) -> NewEvent {
    NewEvent {
        issue_id: ISSUE,
        repo_id: repo(),
        actor_id: Some(UserId(actor)),
        event: ty,
        commit_id: None,
        commit_repo_id: None,
        at: Timestamp(at),
        payload: EventPayload::None,
    }
}

// ---- comments ----

#[test]
fn body_validation_messages() {
    let e = validate_body("  \n").unwrap_err();
    assert_eq!(e[0].full_message(), "Body cannot be blank");
    let e = validate_body(&"a".repeat(BODY_MAX_BYTES + 1)).unwrap_err();
    assert_eq!(e[0].full_message(), "Body is too long (maximum is 65536 characters)");
    assert!(validate_body(&"a".repeat(BODY_MAX_BYTES)).is_ok());
    // bytes, not chars
    assert!(validate_body(&"é".repeat(BODY_MAX_BYTES / 2 + 1)).is_err());
}

#[tokio::test]
async fn edit_history_initial_then_edits() {
    let s = MemComments::default();
    let c = service::create_comment(&s, &new_comment("v1", 100), false).await.unwrap();
    service::edit_comment(&s, c.id, "v2", UserId(9), Timestamp(200)).await.unwrap();
    service::edit_comment(&s, c.id, "v2", UserId(9), Timestamp(250)).await.unwrap(); // unchanged: no edit
    service::edit_comment(&s, c.id, "v3", UserId(7), Timestamp(300)).await.unwrap();
    let edits = s.edits(c.id).await.unwrap();
    let got: Vec<_> = edits.iter().map(|e| (e.editor_id, e.edited_at.0, e.diff.as_str())).collect();
    assert_eq!(
        got,
        vec![(Some(UserId(5)), 100, "v1"), (Some(UserId(9)), 200, "v2"), (Some(UserId(7)), 300, "v3")]
    );
    assert_eq!(s.get(c.id).await.unwrap().body, "v3");
    let err = service::edit_comment(&s, c.id, "", UserId(9), Timestamp(400)).await.unwrap_err();
    assert!(matches!(err, TimelineError::Invalid(_)));
}

#[tokio::test]
async fn converted_issue_rejects_comment() {
    let s = MemComments::default();
    let TimelineError::Invalid(e) = service::create_comment(&s, &new_comment("x", 1), true).await.unwrap_err() else {
        panic!()
    };
    assert_eq!(e[0].full_message(), "Cannot be modified since the issue has been converted to a discussion.");
}

#[tokio::test]
async fn minimize_roles_and_idempotence() {
    let s = MemComments::default();
    let c = service::create_comment(&s, &new_comment("x", 1), false).await.unwrap();
    let maint = MinimizeActor { site_admin: false, can_push: true, staff: false };
    assert!(service::minimize_comment(&s, c.id, maint, Some("r".into()), Classifier::OffTopic).await.unwrap());
    assert!(!service::minimize_comment(&s, c.id, maint, Some("r".into()), Classifier::OffTopic).await.unwrap());
    let m = s.get(c.id).await.unwrap().minimized;
    assert_eq!((m.hidden, m.by, m.classifier), (true, Some(HiddenBy::Maintainer), Some(Classifier::OffTopic)));
    // staff flag only counts for site admins
    let mut m2 = Minimized::default();
    m2.minimize(MinimizeActor { site_admin: false, can_push: false, staff: true }, None, Classifier::Spam);
    assert_eq!(m2.by, Some(HiddenBy::Author));
    m2.minimize(MinimizeActor { site_admin: true, can_push: false, staff: true }, None, Classifier::Abuse);
    assert_eq!(m2.by, Some(HiddenBy::Staff));
    assert!(service::unminimize_comment(&s, c.id, Some("ok".into())).await.unwrap());
    let m = s.get(c.id).await.unwrap().minimized;
    assert_eq!((m.hidden, m.classifier, m.by, m.reason.as_deref()), (false, None, Some(HiddenBy::Maintainer), Some("ok")));
    assert_eq!(Classifier::parse("low-quality"), Some(Classifier::LowQuality));
    assert_eq!(Classifier::parse("OFF_TOPIC"), Some(Classifier::OffTopic));
}

#[test]
fn unminimize_permissions() {
    let base = UnminimizeFacts { actor_present: true, site_admin: false, app_with_write: false, can_push: false, actor_is_author: true };
    let by = |b| Minimized { hidden: true, by: Some(b), ..Default::default() };
    assert!(can_unminimize(&by(HiddenBy::Author), base));
    assert!(!can_unminimize(&by(HiddenBy::Maintainer), base));
    assert!(can_unminimize(&by(HiddenBy::Maintainer), UnminimizeFacts { can_push: true, ..base }));
    assert!(!can_unminimize(&by(HiddenBy::Staff), UnminimizeFacts { can_push: true, ..base }));
    assert!(can_unminimize(&by(HiddenBy::Staff), UnminimizeFacts { site_admin: true, ..base }));
}

// ---- author association ----

#[test]
fn association_precedence() {
    let f = AssociationFacts { author_present: true, ..Default::default() };
    assert_eq!(author_association(Associable::Comment, &f), AuthorAssociation::None);

    let owner = AssociationFacts { author_is_repo_admin: true, author_is_repo_owner: true, ..f.clone() };
    assert_eq!(author_association(Associable::Comment, &owner).as_str(), "OWNER");
    // org-owned: no OWNER badge, falls to COLLABORATOR via owner_id
    let org = AssociationFacts { repo_owned_by_org: true, ..owner.clone() };
    assert_eq!(author_association(Associable::Comment, &org), AuthorAssociation::Collaborator);
    let member = AssociationFacts { author_is_visible_org_member: true, ..org };
    assert_eq!(author_association(Associable::Comment, &member), AuthorAssociation::Member);

    let mq = AssociationFacts { author_is_mannequin: true, ..owner.clone() };
    assert_eq!(author_association(Associable::Comment, &mq), AuthorAssociation::Mannequin);
    assert_eq!(author_association_candidate(Associable::Comment, &mq), AuthorAssociation::Owner);

    let contrib = AssociationFacts { author_is_contributor: true, ..f.clone() };
    assert_eq!(author_association(Associable::Comment, &contrib), AuthorAssociation::Contributor);
}

#[test]
fn first_timer_badges() {
    let f = AssociationFacts {
        author_present: true,
        viewer_present: true,
        viewer_is_repo_member: true,
        author_pr_count_sitewide: 1,
        author_open_pr_count_in_repo: 1,
        ..Default::default()
    };
    let pr_issue = Associable::Issue { has_pull_request: true };
    assert_eq!(author_association(pr_issue, &f), AuthorAssociation::FirstTimer);
    assert_eq!(author_association(Associable::PullRequest, &f), AuthorAssociation::FirstTimeContributor);
    // never on comments, never for plain issues
    assert_eq!(author_association(Associable::Comment, &f), AuthorAssociation::None);
    assert_eq!(author_association(Associable::Issue { has_pull_request: false }, &f), AuthorAssociation::None);
    // viewer must be able to see first-time contributors
    let outsider = AssociationFacts { viewer_is_repo_member: false, ..f.clone() };
    assert_eq!(author_association(pr_issue, &outsider), AuthorAssociation::None);
    let bot = AssociationFacts { author_is_bot: true, ..f.clone() };
    assert_eq!(author_association(pr_issue, &bot), AuthorAssociation::None);
    let seasoned = AssociationFacts { author_pr_count_sitewide: 3, ..f };
    assert_eq!(author_association(pr_issue, &seasoned), AuthorAssociation::FirstTimeContributor);
}

// ---- reactions ----

#[test]
fn emotion_names() {
    let labels: Vec<_> = Emotion::ALL.iter().map(|e| e.label()).collect();
    assert_eq!(labels, ["+1", "-1", "laugh", "hooray", "confused", "heart", "rocket", "eyes"]);
    assert_eq!(Emotion::from_content("thinking_face"), Some(Emotion::Confused));
    assert_eq!(Emotion::from_label("LAUGH"), Some(Emotion::Laugh));
    assert_eq!(Emotion::from_platform_enum("THUMBS_UP"), Some(Emotion::ThumbsUp));
    assert_eq!(parse_content("laugh").unwrap_err().full_message(), "Content is not a valid emotion for this subject");
}

#[tokio::test]
async fn react_is_idempotent_and_rollup_shape() {
    let s = MemReactions::default();
    let subj = ReactionSubject::IssueComment(CommentId(3));
    let (_, st) = service::react(&s, subj, UserId(1), "+1", false, Timestamp(1)).await.unwrap();
    assert_eq!(st, ReactStatus::Created);
    let (_, st) = service::react(&s, subj, UserId(1), "+1", false, Timestamp(2)).await.unwrap();
    assert_eq!(st, ReactStatus::Exists);
    service::react(&s, subj, UserId(1), "heart", false, Timestamp(3)).await.unwrap();
    service::react(&s, subj, UserId(2), "+1", false, Timestamp(4)).await.unwrap();
    assert_eq!(
        service::react(&s, subj, UserId(2), "+1", true, Timestamp(4)).await.unwrap_err(),
        TimelineError::Locked
    );

    let counts = service::reaction_counts(&s, subj, true).await.unwrap();
    assert_eq!(
        counts.rollup("https://x/r").to_json(),
        r#"{"url":"https://x/r","total_count":3,"+1":2,"-1":0,"laugh":0,"hooray":0,"confused":0,"heart":1,"rocket":0,"eyes":0}"#
    );
    s.hide_user(UserId(2));
    assert_eq!(service::reaction_counts(&s, subj, true).await.unwrap().rollup("u").total_count, 2);
    assert_eq!(service::reaction_counts(&s, subj, false).await.unwrap().rollup("u").total_count, 3);

    assert_eq!(service::unreact(&s, subj, UserId(1), "+1", false).await.unwrap(), ReactStatus::Deleted);
    assert_eq!(service::unreact(&s, subj, UserId(1), "+1", false).await.unwrap(), ReactStatus::Deleted);
    assert_eq!(s.list(subj).await.unwrap().len(), 2);
}

// ---- events ----

#[test]
fn event_type_table() {
    assert_eq!(EventType::ALL.len(), 80);
    for t in EventType::ALL {
        assert_eq!(EventType::parse(t.as_str()), Some(*t));
    }
    assert_eq!(EventType::Renamed.platform_type_name(), "RenamedTitleEvent");
    assert_eq!(EventType::AddedToProjectV2.platform_type_name(), "AddedToProjectV2Event");
    assert_eq!(EventType::HeadRefForcePushed.platform_type_name(), "HeadRefForcePushedEvent");
    assert!(EventType::parse("bogus").is_none());
    assert!(EventType::Closed.is_simple());
    assert!(!EventType::Labeled.is_simple());
    assert!(EventType::BlockingAdded.is_cross_issue_subject());
}

#[tokio::test]
async fn event_payload_validation_and_ref_truncation() {
    let s = MemEvents::default();
    let mut e = ev(EventType::Renamed, 1, 1);
    e.payload = EventPayload::Rename { from: "a".into(), to: "x".repeat(1025) };
    let TimelineError::Invalid(errs) = service::record_event(&s, &e).await.unwrap_err() else { panic!() };
    assert_eq!(errs[0].full_message(), "Title is is too long (maximum is 256 characters)");
    e.payload = EventPayload::Label { label_id: None, name: "bug".into(), color: "f00".into(), text_color: None };
    assert!(service::record_event(&s, &e).await.is_err());
    let mut e = ev(EventType::Labeled, 1, 1);
    assert!(service::record_event(&s, &e).await.is_err(), "labeled needs a label payload");
    e.payload = EventPayload::Label { label_id: Some(LabelId(1)), name: "bug".into(), color: "f00".into(), text_color: None };
    service::record_event(&s, &e).await.unwrap();

    let mut e = ev(EventType::HeadRefDeleted, 1, 1);
    e.payload = EventPayload::Ref { ref_name: Some("r".repeat(300)), before_commit_oid: None, after_commit_oid: None };
    let saved = service::record_event(&s, &e).await.unwrap();
    let EventPayload::Ref { ref_name: Some(r), .. } = saved.payload else { panic!() };
    assert_eq!(r.len(), 255);
}

#[test]
fn truncate_ref_quirks() {
    assert_eq!(truncate_ref("ab😀cd"), "ab");
    assert_eq!(truncate_ref("😀cd"), "😀cd"); // Ruby ref[0..-1]
    assert_eq!(truncate_ref("main"), "main");
}

// ---- timeline ----

#[test]
fn cursor_round_trip_and_legacy_bytes() {
    let k = cursor::CursorKey { millis: 1_700_000_000_123, priority: 1, id: "42".into() };
    let c = cursor::encode(&k);
    assert_eq!(cursor::decode(&c).unwrap(), k);
    // Ruby: Base64.urlsafe_encode64("cursor:v2:" + MessagePack.pack([1, 0, "7"]))
    assert_eq!(cursor::encode(&cursor::CursorKey { millis: 1, priority: 0, id: "7".into() }), "Y3Vyc29yOnYyOpMBAKE3");
    assert_eq!(cursor::decode("Y3Vyc29yOnYyOpMBAKE3").unwrap().id, "7");
    assert_eq!(cursor::decode("bm9wZQ=="), Err(TimelineError::BadCursor));
    assert_eq!(cursor::decode("!!"), Err(TimelineError::BadCursor));
}

async fn fixture() -> (MemComments, MemEvents) {
    let c = MemComments::default();
    let e = MemEvents::default();
    // Same timestamp for a comment and an event: comment (priority 0) first.
    c.insert(&new_comment("first", 1_000)).await.unwrap(); // CommentId(1)
    e.append(&ev(EventType::Labeled, 1_000, 2)).await.unwrap(); // IssueEventId(1)
    e.append(&ev(EventType::Subscribed, 2_000, 2)).await.unwrap(); // 2, invisible
    c.insert(&new_comment("second", 3_000)).await.unwrap(); // 2
    e.append(&ev(EventType::Closed, 4_000, 3)).await.unwrap(); // 3
    e.append(&ev(EventType::AddedToProject, 4_500, 2)).await.unwrap(); // 4, classic: never shown
    e.append(&ev(EventType::Merged, 5_000, 4)).await.unwrap(); // 5
    (c, e)
}

fn names(p: &Page) -> Vec<String> {
    p.items.iter().map(|i| format!("{}:{}", i.kind.type_name(), i.id)).collect()
}

#[tokio::test]
async fn timeline_order_and_filters() {
    let (c, e) = fixture().await;
    let q = TimelineQuery { visible_events_only: true, ..Default::default() };
    let all = service::timeline_page(&c, &e, ISSUE, &[], &Visibility::default(), &q, &PageRequest::default())
        .await
        .unwrap();
    assert_eq!(names(&all), ["IssueComment:1", "LabeledEvent:1", "IssueComment:2", "ClosedEvent:3", "MergedEvent:5"]);

    // Spammy actor 4: merged is allowlisted. Blocked actor 3 drops closed.
    let vis = Visibility {
        spammy_users: [UserId(4), UserId(2)].into(),
        blocked_by_viewer: [UserId(3)].into(),
        ..Default::default()
    };
    let p = service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &PageRequest::default()).await.unwrap();
    assert_eq!(names(&p), ["IssueComment:1", "IssueComment:2", "MergedEvent:5"]);

    // item_types and since
    let q2 = TimelineQuery {
        item_types: Some(vec!["IssueComment".into()]),
        since: Some(Timestamp(1_000)),
        ..Default::default()
    };
    let p = service::timeline_page(&c, &e, ISSUE, &[], &Visibility::default(), &q2, &PageRequest::default())
        .await
        .unwrap();
    assert_eq!(names(&p), ["IssueComment:2"]);
    assert_eq!(p.total_count, 2, "total_count ignores since");
}

#[tokio::test]
async fn timeline_pagination() {
    let (c, e) = fixture().await;
    let q = TimelineQuery { visible_events_only: true, ..Default::default() };
    let vis = Visibility::default();
    let p1 = service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &PageRequest { first: Some(2), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(names(&p1), ["IssueComment:1", "LabeledEvent:1"]);
    assert!(p1.has_next_page && !p1.has_previous_page);

    let req = PageRequest { first: Some(2), after: p1.end_cursor.clone(), ..Default::default() };
    let p2 = service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &req).await.unwrap();
    assert_eq!(names(&p2), ["IssueComment:2", "ClosedEvent:3"]);
    assert!(p2.has_next_page);
    assert!(!p2.has_previous_page, "legacy: with `first`, previous is computed from paged vs sliced first");

    let req = PageRequest { last: Some(2), before: p2.end_cursor.clone(), ..Default::default() };
    let p3 = service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &req).await.unwrap();
    assert_eq!(names(&p3), ["LabeledEvent:1", "IssueComment:2"]);
    assert!(p3.has_previous_page);

    let focus = PageRequest { focus: Some(ItemRef::Comment(CommentId(2))), focus_neighbor_count: 1, ..Default::default() };
    let pf = service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &focus).await.unwrap();
    assert_eq!(names(&pf), ["LabeledEvent:1", "IssueComment:2", "ClosedEvent:3"]);
    assert_eq!((pf.before_focus_count, pf.after_focus_count), (1, 1));
    assert!(pf.has_next_page && pf.has_previous_page);

    let hf = PageRequest { has_focus: true, ..Default::default() };
    assert!(service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &hf).await.unwrap().items.is_empty());

    let skip = PageRequest { skip: Some(4), first: Some(5), ..Default::default() };
    let ps = service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &skip).await.unwrap();
    assert_eq!(names(&ps), ["MergedEvent:5"]);
    assert!(!ps.has_next_page);

    let bad = PageRequest { after: Some("zzz".into()), ..Default::default() };
    assert_eq!(
        service::timeline_page(&c, &e, ISSUE, &[], &vis, &q, &bad).await.unwrap_err(),
        TimelineError::BadCursor
    );
}

#[test]
fn cursor_ids_compare_as_strings() {
    // Legacy cursor_key uses id.to_s, so id 10 sorts before id 9 within the
    // same millisecond and priority; the cursor filter follows that.
    let a = Placeholder::comment(CommentId(9), Timestamp(1_000));
    let b = Placeholder::comment(CommentId(10), Timestamp(1_000));
    assert!(b.cursor_key() < a.cursor_key());
    assert_eq!(a.sort_cmp(&b), std::cmp::Ordering::Less);
}
