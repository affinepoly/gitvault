//! The service over real bare repositories: objects through `CliGistGit`,
//! the branch through `UpdateRefService` over `GitCli`.

use gitvault_core::auth::Principal;
use gitvault_gists::git_cli::CliGistGit;
use gitvault_gists::memory::{FixedClock, MemCredentials, MemGistStore, MemUsers};
use gitvault_gists::ref_writer::{CoreGistRefs, GistRefAuthorizer};
use gitvault_gists::service::{GistService, UpdateGist};
use gitvault_gists::validation::{Content, FileParam};
use gitvault_gists::GistError;
use gitvault_git::{FlatLocator, GitCli};

fn text(key: &str, content: &str) -> FileParam {
    FileParam { key: key.into(), filename: None, content: Some(Content::Text(content.into())), null: false }
}

#[tokio::test]
async fn create_update_fork_history_over_git() {
    let tmp = tempfile::tempdir().unwrap();
    let store = MemGistStore::default();
    let users = MemUsers::default();
    users.add(1, "octo");
    users.add(2, "hubot");
    let svc = GistService {
        refs: CoreGistRefs {
            refs: GitCli::new(FlatLocator::new(tmp.path())),
            tx: gitvault_core::memory::MemDb::default(),
            reconcile: gitvault_core::memory::MemReconcile::default(),
            authz: GistRefAuthorizer(store.clone()),
            protections: gitvault_core::memory::MemProtections::default(),
            hooks: gitvault_core::memory::MemHooks::default(),
            rulesets: gitvault_core::memory::MemRulesets::default(),
        },
        store,
        git: CliGistGit::new(FlatLocator::new(tmp.path())),
        users,
        creds: MemCredentials::default(),
        clock: FixedClock::at(1_700_000_000),
    };
    let me = Principal::actor(1);
    let g = svc.create(&me, true, None, &[text("b.txt", "one\ntwo\n"), text("a.rb", "puts 1\n")]).await.unwrap();
    let head = svc.head(&g).await.unwrap().unwrap();
    let files = svc.files_at(&g, Some(&head)).await.unwrap();
    assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.rb", "b.txt"]);
    assert_eq!(files[1].data, b"one\ntwo\n");

    let rename = FileParam { key: "a.rb".into(), filename: Some("c.rb".into()), content: None, null: false };
    let delete = FileParam { key: "b.txt".into(), filename: None, content: None, null: true };
    svc.update(&me, &g.repo_name, UpdateGist { description: None, files: vec![rename, delete] }).await.unwrap();
    let head2 = svc.head(&g).await.unwrap().unwrap();
    let files = svc.files_at(&g, Some(&head2)).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "c.rb");
    assert_eq!(files[0].data, b"puts 1\n");

    let h = svc.history(&g, None, 0, 30).await.unwrap();
    assert_eq!(h.len(), 2);
    assert_eq!(h[0].oid, head2);
    // b.txt removed (2 lines), a.rb -> c.rb counted as delete + add
    assert_eq!(h[0].stats.unwrap().deletions, 3);
    assert_eq!(h[0].stats.unwrap().additions, 1);
    assert_eq!(h[1].stats.unwrap().additions, 3);
    assert_eq!(h[1].author_email, "1+octo@users.noreply.gitvault.com");
    assert_eq!(svc.history(&g, None, 1, 30).await.unwrap().len(), 1);

    // an abbreviated revision resolves to the first commit
    assert_eq!(svc.resolve(&g, &head.as_str()[..10]).await.unwrap(), Some(head.clone()));
    assert_eq!(svc.resolve(&g, "HEAD~1").await.unwrap(), None);

    // a fork copies the objects and points its branch at the parent's head
    let f = svc.fork(&Principal::actor(2), &g.repo_name).await.unwrap();
    assert_eq!(svc.head(&f).await.unwrap(), Some(head2.clone()));
    assert_eq!(svc.history(&f, None, 0, 30).await.unwrap().len(), 2);

    // a stale write is a conflict, not an overwrite: someone else (the ref
    // write path) moved nothing, so drive the CAS directly with an old value
    use gitvault_gists::ports::GistRefs;
    let stale = svc.refs.advance(&me, g.repo_id, &g.default_branch, Some(&head), &head).await;
    assert!(stale.is_err());
    // the ref write path refuses non-owners
    assert!(svc.refs.advance(&Principal::actor(2), g.repo_id, &g.default_branch, Some(&head2), &head).await.is_err());

    assert_eq!(
        svc.update(&Principal::actor(2), &g.repo_name, UpdateGist::default()).await,
        Err(GistError::Denied)
    );
}
