use std::sync::Arc;

use gitvault_authz::RepoRole;
use gitvault_issues::{IssueStore, MemIssueStore, NewIssue};

use crate::*;
use crate::ids::{IssueNumber, RepoId, UserId};

fn repo() -> RepoId {
    RepoId::new(1).unwrap()
}

fn svc() -> DiscussionService<MemDiscussionStore, MemSequence> {
    DiscussionService::new(MemDiscussionStore::new(), MemSequence::default())
}

fn reader(u: u64) -> Access {
    Access::new(UserId(u), Some(RepoRole::Read))
}

fn maintainer() -> Access {
    Access::new(UserId(99), Some(RepoRole::Maintain))
}

async fn cat(s: &DiscussionService<MemDiscussionStore, MemSequence>, name: &str) -> Category {
    s.enable(repo(), 0).await.unwrap().into_iter().find(|c| c.name == name).unwrap()
}

fn new(c: &Category, author: u64) -> NewDiscussion {
    NewDiscussion { repo: repo(), category: c.id, author: UserId(author), title: " Hello ".into(), body: "body".into() }
}

#[tokio::test]
async fn seeds_six_categories_with_formats() {
    let s = svc();
    let cats = s.enable(repo(), 0).await.unwrap();
    let slugs: Vec<_> = cats.iter().map(|c| c.slug.as_str()).collect();
    assert_eq!(slugs, ["announcements", "general", "q-a", "ideas", "show-and-tell", "polls"]);
    assert_eq!(cats[0].format(), DiscussionFormat::Announcement);
    assert_eq!(cats[2].format(), DiscussionFormat::QuestionAnswer);
    assert_eq!(cats[5].format(), DiscussionFormat::Poll);
    // idempotent
    assert_eq!(s.enable(repo(), 0).await.unwrap().len(), 6);
}

#[tokio::test]
async fn category_rules() {
    let s = svc();
    s.enable(repo(), 0).await.unwrap();
    let spec = CategorySpec { name: "General".into(), emoji: ":tada:".into(), ..Default::default() };
    assert_eq!(s.create_category(&reader(1), repo(), spec.clone(), 0).await.unwrap_err(), DiscussionError::Forbidden);
    let tp = Access::new(UserId(2), Some(RepoRole::TriagePlus));
    let err = s.create_category(&tp, repo(), spec, 0).await.unwrap_err();
    assert_eq!(err.validation()[0].message, "has already been taken");
    let bad = CategorySpec { name: " ".into(), emoji: ":a: :b:".into(), ..Default::default() };
    let err = s.create_category(&tp, repo(), bad, 0).await.unwrap_err();
    let msgs: Vec<_> = err.validation().iter().map(|e| e.full_message()).collect();
    assert_eq!(msgs, ["Name can't be blank", "Emoji can only be one emoji"]);
    for i in 0..19 {
        let spec = CategorySpec { name: format!("c{i}"), emoji: ":tada:".into(), ..Default::default() };
        s.create_category(&tp, repo(), spec, 0).await.unwrap();
    }
    let spec = CategorySpec { name: "x".into(), emoji: ":tada:".into(), ..Default::default() };
    let err = s.create_category(&tp, repo(), spec, 0).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "Repository can only have a maximum of 25 categories");
}

#[tokio::test]
async fn numbers_share_the_issue_sequence() {
    let issues = Arc::new(MemIssueStore::default());
    let s = DiscussionService::new(MemDiscussionStore::new(), IssueSequence(issues.clone()));
    let general = s.enable(repo(), 0).await.unwrap().remove(1);
    let i = issues
        .create_issue(NewIssue::new(repo(), UserId(1), "issue"), gitvault_issues::ASSIGNEE_LIMIT)
        .await
        .unwrap();
    assert_eq!(i.number, IssueNumber(1));
    let (d, ev) = s.create_discussion(&reader(1), new(&general, 1), None, 5).await.unwrap();
    assert_eq!(d.number, IssueNumber(2));
    assert_eq!(d.title, "Hello");
    assert!(matches!(&ev[0], Event::Discussion(e) if e.action == DiscussionEventAction::Created));
    assert_eq!(issues.allocate_number(repo()).await.unwrap(), IssueNumber(3));
}

#[tokio::test]
async fn validation_and_announcements() {
    let s = svc();
    let ann = cat(&s, "Announcements").await;
    let err = s.create_discussion(&reader(1), new(&ann, 1), None, 0).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "Category is not accessible to the actor");
    s.create_discussion(&maintainer(), new(&ann, 99), None, 0).await.unwrap();
    let general = cat(&s, "General").await;
    let mut n = new(&general, 1);
    n.title = "  ".into();
    n.body = String::new();
    let err = s.create_discussion(&reader(1), n, None, 0).await.unwrap_err();
    let msgs: Vec<_> = err.validation().iter().map(|e| e.full_message()).collect();
    assert_eq!(msgs, ["Title can't be blank", "Body can't be blank"]);
}

#[tokio::test]
async fn threads_are_one_level_deep() {
    let s = svc();
    let general = cat(&s, "General").await;
    let (d, _) = s.create_discussion(&reader(1), new(&general, 1), None, 0).await.unwrap();
    let (top, _) = s.add_comment(&reader(2), repo(), d.number, "hi".into(), None, 1).await.unwrap();
    let (reply, _) = s.add_comment(&reader(3), repo(), d.number, "re".into(), Some(top.id), 2).await.unwrap();
    let err = s.add_comment(&reader(3), repo(), d.number, "re".into(), Some(reply.id), 3).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "Parent comment is already in a thread, cannot reply to it");
    let err = s.add_comment(&reader(3), repo(), d.number, "x".into(), Some(CommentId(999)), 3).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "Parent comment does not exist");
    assert_eq!(s.store.comment(top.id).await.unwrap().unwrap().reply_count, 1);
    let (d, _) = s.load(repo(), d.number).await.unwrap();
    assert_eq!(d.comment_count, 2);
}

#[tokio::test]
async fn answers_need_an_answerable_category() {
    let s = svc();
    let qa = cat(&s, "Q&A").await;
    let general = cat(&s, "General").await;
    let (d, _) = s.create_discussion(&reader(1), new(&qa, 1), None, 0).await.unwrap();
    let (c1, _) = s.add_comment(&reader(2), repo(), d.number, "a".into(), None, 1).await.unwrap();
    let (c2, _) = s.add_comment(&reader(3), repo(), d.number, "b".into(), None, 1).await.unwrap();
    // a stranger cannot choose
    assert_eq!(s.mark_answer(&reader(5), c1.id, 2).await.unwrap_err(), DiscussionError::Forbidden);
    // the author can
    let (d2, ev) = s.mark_answer(&reader(1), c1.id, 2).await.unwrap();
    assert_eq!(d2.chosen_comment, Some(c1.id));
    assert!(matches!(&ev[0], Event::Discussion(e) if e.action == DiscussionEventAction::Answered && e.answer == Some(c1.id)));
    let err = s.mark_answer(&reader(1), c2.id, 2).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "Comment belongs to a discussion that is already answered");
    let err = s.unmark_answer(&reader(1), c2.id).await.unwrap_err();
    assert_eq!(err.validation()[0].message, "is not currently marked as the answer");
    s.unmark_answer(&reader(1), c1.id).await.unwrap();

    let (g, _) = s.create_discussion(&reader(1), new(&general, 1), None, 0).await.unwrap();
    let (gc, _) = s.add_comment(&reader(2), repo(), g.number, "a".into(), None, 1).await.unwrap();
    let err = s.mark_answer(&reader(1), gc.id, 2).await.unwrap_err();
    assert_eq!(err.validation()[0].message, "does not belong to a discussion in a category that supports answers");
}

#[tokio::test]
async fn locking_blocks_non_writers() {
    let s = svc();
    let general = cat(&s, "General").await;
    let (d, _) = s.create_discussion(&reader(1), new(&general, 1), None, 0).await.unwrap();
    assert_eq!(s.lock(&reader(1), repo(), d.number, false, 1).await.unwrap_err(), DiscussionError::Forbidden);
    let triage = Access::new(UserId(7), Some(RepoRole::Triage));
    let (l, ev) = s.lock(&triage, repo(), d.number, false, 1).await.unwrap();
    assert_eq!(l.api_state(), "locked");
    assert_eq!(ev.len(), 1);
    assert_eq!(s.add_comment(&reader(2), repo(), d.number, "x".into(), None, 2).await.unwrap_err(), DiscussionError::Forbidden);
    let writer = Access::new(UserId(8), Some(RepoRole::Write));
    s.add_comment(&writer, repo(), d.number, "x".into(), None, 2).await.unwrap();
    let err = s.set_upvote(&reader(2), repo(), d.number, true).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "User can't vote at this time");
    // announcements need maintain to lock
    let ann = cat(&s, "Announcements").await;
    let (a, _) = s.create_discussion(&maintainer(), new(&ann, 99), None, 0).await.unwrap();
    assert_eq!(s.lock(&triage, repo(), a.number, false, 1).await.unwrap_err(), DiscussionError::Forbidden);
    s.lock(&maintainer(), repo(), a.number, false, 1).await.unwrap();
}

#[tokio::test]
async fn polls_and_upvotes() {
    let s = svc();
    let polls = cat(&s, "Polls").await;
    let bad = PollSpec { question: "q".into(), options: vec!["one".into(), " ".into()] };
    let err = s.create_discussion(&reader(1), new(&polls, 1), Some(bad), 0).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "Options is too short (minimum is 2 characters)");
    let spec = PollSpec { question: "q".into(), options: vec!["a".into(), "b".into()] };
    let (d, _) = s.create_discussion(&reader(1), new(&polls, 1), Some(spec), 0).await.unwrap();
    let poll = s.store.poll(d.id).await.unwrap().unwrap();
    let opt = poll.options[0].id;
    let p = s.vote(&reader(2), repo(), d.number, opt).await.unwrap();
    assert_eq!(p.total_vote_count, 1);
    let err = s.vote(&reader(2), repo(), d.number, opt).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "User has already voted on this poll");
    // cannot move a poll out of a poll category
    let general = cat(&s, "General").await;
    let err = s.update_discussion(&reader(1), repo(), d.number, DiscussionEdit { category: Some(general.id), ..Default::default() }, 1).await.unwrap_err();
    assert_eq!(err.validation()[0].message, "cannot change a poll's category");
    assert_eq!(s.set_upvote(&reader(3), repo(), d.number, true).await.unwrap().upvote_count, 1);
    assert_eq!(s.set_upvote(&reader(3), repo(), d.number, true).await.unwrap().upvote_count, 1);
    assert_eq!(s.set_upvote(&reader(3), repo(), d.number, false).await.unwrap().upvote_count, 0);
}

#[tokio::test]
async fn pins_close_edit_events() {
    let s = svc();
    let general = cat(&s, "General").await;
    let writer = Access::new(UserId(8), Some(RepoRole::Write));
    let mut numbers = vec![];
    for _ in 0..5 {
        numbers.push(s.create_discussion(&reader(1), new(&general, 1), None, 0).await.unwrap().0.number);
    }
    for n in &numbers[..4] {
        s.pin(&writer, repo(), *n).await.unwrap();
    }
    let err = s.pin(&writer, repo(), numbers[4]).await.unwrap_err();
    assert_eq!(err.validation()[0].message, "must be less than 4");
    s.pin_to_category(&writer, repo(), numbers[0]).await.unwrap();
    let err = s.pin_to_category(&writer, repo(), numbers[0]).await.unwrap_err();
    assert_eq!(err.validation()[0].message, "is already pinned to this category");

    let (d, ev) = s.close(&reader(1), repo(), numbers[0], CloseReason::Outdated, 3).await.unwrap();
    assert_eq!(d.state_reason, Some(StateReason::Outdated));
    assert_eq!(ev.len(), 1);
    assert!(s.close(&reader(1), repo(), numbers[0], CloseReason::Outdated, 3).await.unwrap().1.is_empty());
    let (d, _) = s.reopen(&reader(1), repo(), numbers[0], 4).await.unwrap();
    assert_eq!(d.state_reason, Some(StateReason::Reopened));

    let (_, ev) = s
        .update_discussion(&reader(1), repo(), numbers[1], DiscussionEdit { title: Some("New".into()), ..Default::default() }, 5)
        .await
        .unwrap();
    match &ev[0] {
        Event::Discussion(e) => {
            assert_eq!(e.action, DiscussionEventAction::Edited);
            assert_eq!(e.changes.as_ref().unwrap().title.as_deref(), Some("Hello"));
        }
        _ => panic!(),
    }
    assert_eq!(
        s.update_discussion(&reader(2), repo(), numbers[1], DiscussionEdit { title: Some("x".into()), ..Default::default() }, 5).await.unwrap_err(),
        DiscussionError::Forbidden
    );
}

#[tokio::test]
async fn delete_category_reassigns() {
    let s = svc();
    let ideas = cat(&s, "Ideas").await;
    let general = cat(&s, "General").await;
    let polls = cat(&s, "Polls").await;
    let (d, _) = s.create_discussion(&reader(1), new(&ideas, 1), None, 0).await.unwrap();
    let writer = Access::new(UserId(8), Some(RepoRole::Write));
    assert_eq!(s.delete_category(&writer, repo(), ideas.id, general.id, 1).await.unwrap_err(), DiscussionError::Forbidden);
    assert_eq!(s.delete_category(&maintainer(), repo(), ideas.id, polls.id, 1).await.unwrap_err(), DiscussionError::NotFound);
    s.delete_category(&maintainer(), repo(), ideas.id, general.id, 1).await.unwrap();
    assert_eq!(s.load(repo(), d.number).await.unwrap().1.id, general.id);
}

#[tokio::test]
async fn converts_issue_with_fresh_number() {
    let issues = Arc::new(MemIssueStore::default());
    let s = DiscussionService::new(MemDiscussionStore::new(), IssueSequence(issues.clone()));
    s.enable(repo(), 0).await.unwrap();
    let mut i = issues
        .create_issue(NewIssue::new(repo(), UserId(1), "issue"), gitvault_issues::ASSIGNEE_LIMIT)
        .await
        .unwrap();
    i.locked = true;
    assert_eq!(s.convert_issue(&reader(1), &i, None, 0, 1).await.unwrap_err(), DiscussionError::Forbidden);
    let triage = Access::new(UserId(7), Some(RepoRole::Triage));
    let (d, _) = s.convert_issue(&triage, &i, None, 3, 1).await.unwrap();
    assert_eq!(d.number, IssueNumber(2));
    assert_eq!(d.issue, Some(i.id));
    assert!(d.locked());
    assert_eq!(s.load(repo(), d.number).await.unwrap().1.slug, "general");
}

#[tokio::test]
async fn org_discussions_use_one_repo() {
    let s = svc();
    s.configure_org(OrgId(5), repo(), 0).await.unwrap();
    assert_eq!(s.org_repo(OrgId(5)).await.unwrap(), Some(repo()));
    assert_eq!(s.store.list_categories(repo()).await.unwrap().len(), 6);
    let err = s.configure_org(OrgId(6), repo(), 0).await.unwrap_err();
    assert_eq!(err.validation()[0].full_message(), "Repository has already been taken");
}

#[test]
fn slugs() {
    assert_eq!(slug_for_name("Q&A"), "q-a");
    assert_eq!(slug_for_name("Show and tell!"), "show-and-tell");
}
