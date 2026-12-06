use gitvault_core::auth::{CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::auth::Action;

use super::*;
use crate::memory::{mem_service, MemService};
use crate::validation::CONTENTS_EMPTY_MESSAGE;

fn svc() -> MemService {
    let s = mem_service(1_700_000_000);
    s.users.add(1, "octo");
    s.users.add(2, "hubot");
    s
}

fn text(key: &str, content: &str) -> FileParam {
    FileParam { key: key.into(), filename: None, content: Some(Content::Text(content.into())), null: false }
}

async fn names(s: &MemService, g: &Gist) -> Vec<String> {
    let head = s.head(g).await.unwrap();
    s.files_at(g, head.as_ref()).await.unwrap().into_iter().map(|f| f.name).collect()
}

#[tokio::test]
async fn create_commits_through_ref_path() {
    let s = svc();
    let me = Principal::actor(1);
    let g = s.create(&me, true, Some("d".into()), &[text("a.rb", "puts 1"), text("", "x")]).await.unwrap();
    assert_eq!(g.default_branch, "main");
    assert_eq!(names(&s, &g).await, ["a.rb", "gistfile1.txt"]);
    // the ref write went through UpdateRefService: one history record
    assert_eq!(s.refs.tx.records().len(), 1);
    let h = s.history(&g, None, 0, 30).await.unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].stats.unwrap().additions, 2);
}

#[tokio::test]
async fn create_requires_user_and_files() {
    let s = svc();
    assert_eq!(s.create(&Principal::Anonymous, true, None, &[text("a", "b")]).await, Err(GistError::AuthenticationRequired));
    assert_eq!(
        s.create(&Principal::actor(1), true, None, &[]).await,
        Err(GistError::Invalid(vec![FieldError::new("contents", CONTENTS_EMPTY_MESSAGE)]))
    );
}

#[derive(Debug)]
struct NoGist;
impl CredentialGrant for NoGist {
    fn kind(&self) -> CredentialKind {
        CredentialKind::FineGrainedToken
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        true
    }
}

#[tokio::test]
async fn token_without_gist_permission_is_denied() {
    let s = svc();
    let p = Principal::with_grant(1, std::sync::Arc::new(NoGist));
    assert_eq!(s.create(&p, true, None, &[text("a", "b")]).await, Err(GistError::Denied));
    s.creds.allow(1);
    assert!(s.create(&p, true, None, &[text("a", "b")]).await.is_ok());
}

#[tokio::test]
async fn update_renames_deletes_and_keeps_history() {
    let s = svc();
    let me = Principal::actor(1);
    let g = s.create(&me, false, None, &[text("a", "1"), text("b", "2")]).await.unwrap();
    let rename = FileParam { key: "a".into(), filename: Some("c".into()), content: None, null: false };
    let delete = FileParam { key: "b".into(), filename: None, content: None, null: true };
    let g2 = s
        .update(&me, &g.repo_name, UpdateGist { description: Some(Some("new".into())), files: vec![rename, delete] })
        .await
        .unwrap();
    assert_eq!(g2.description.as_deref(), Some("new"));
    assert_eq!(names(&s, &g2).await, ["c"]);
    assert_eq!(s.history(&g2, None, 0, 30).await.unwrap().len(), 2);

    // deleting the last file is refused
    let delete = FileParam { key: "c".into(), filename: None, content: None, null: true };
    assert_eq!(
        s.update(&me, &g.repo_name, UpdateGist { description: None, files: vec![delete] }).await,
        Err(GistError::Invalid(vec![FieldError::new("contents", CONTENTS_EMPTY_MESSAGE)]))
    );
    // others cannot edit
    assert_eq!(
        s.update(&Principal::actor(2), &g.repo_name, UpdateGist::default()).await,
        Err(GistError::Denied)
    );
}

#[tokio::test]
async fn fork_star_comment() {
    let s = svc();
    let me = Principal::actor(1);
    let other = Principal::actor(2);
    let g = s.create(&me, true, Some("x".into()), &[text("a", "1")]).await.unwrap();
    assert_eq!(s.fork(&me, &g.repo_name).await, Err(GistError::OwnFork));
    let f = s.fork(&other, &g.repo_name).await.unwrap();
    assert_eq!(f.parent_id, Some(g.id));
    assert_eq!(f.description.as_deref(), Some("x"));
    assert_eq!(names(&s, &f).await, ["a"]);
    // same fork again
    assert_eq!(s.fork(&other, &g.repo_name).await.unwrap().id, f.id);
    let (forks, total) = s.forks(&me, &g, Page { page: 1, per_page: 30 }).await.unwrap();
    assert_eq!((forks.len(), total), (1, 1));

    assert!(!s.is_starred(&other, &g.repo_name).await.unwrap());
    s.set_star(&other, &g.repo_name, true).await.unwrap();
    assert!(s.is_starred(&other, &g.repo_name).await.unwrap());
    let (starred, _) = s.list_starred(&other, None, Page { page: 1, per_page: 30 }).await.unwrap();
    assert_eq!(starred[0].id, g.id);

    let c = s.create_comment(&other, &g, Some("hi".into())).await.unwrap();
    assert_eq!(
        s.create_comment(&other, &g, Some(" ".into())).await,
        Err(GistError::Invalid(vec![FieldError::new("body", "can't be blank")]))
    );
    assert_eq!(s.update_comment(&me, &g, c.id, Some("no".into())).await, Err(GistError::Denied));
    s.update_comment(&other, &g, c.id, Some("edited".into())).await.unwrap();
    assert_eq!(s.comment_count(&g).await.unwrap(), 1);
    s.delete_comment(&other, &g, c.id).await.unwrap();
    assert_eq!(s.comment_count(&g).await.unwrap(), 0);

    s.users.block(1, 2);
    assert_eq!(s.create_comment(&other, &g, Some("hi".into())).await, Err(GistError::Blocked));
}

#[tokio::test]
async fn secret_gists_listed_only_for_owner() {
    let s = svc();
    let me = Principal::actor(1);
    s.create(&me, false, None, &[text("a", "1")]).await.unwrap();
    s.create(&me, true, None, &[text("a", "1")]).await.unwrap();
    let page = Page { page: 1, per_page: 30 };
    assert_eq!(s.list_for_user(&me, 1, None, page).await.unwrap().1, 2);
    assert_eq!(s.list_for_user(&Principal::actor(2), 1, None, page).await.unwrap().1, 1);
    assert_eq!(s.list_public(&Principal::Anonymous, None, page).await.unwrap().1, 1);
}

#[tokio::test]
async fn delete_and_revisions() {
    let s = svc();
    let me = Principal::actor(1);
    let g = s.create(&me, true, None, &[text("a", "1")]).await.unwrap();
    let first = s.head(&g).await.unwrap().unwrap();
    s.update(&me, &g.repo_name, UpdateGist { description: None, files: vec![text("a", "2")] }).await.unwrap();
    // counter oids share long prefixes; abbreviations are tested over git
    let rev = s.resolve(&g, first.as_str()).await.unwrap().unwrap();
    assert_eq!(rev, first);
    let files = s.files_at(&g, Some(&rev)).await.unwrap();
    assert_eq!(files[0].data, b"1");
    s.delete(&me, &g.repo_name).await.unwrap();
    assert_eq!(s.find(&me, &g.repo_name).await, Err(GistError::NotFound));
}
