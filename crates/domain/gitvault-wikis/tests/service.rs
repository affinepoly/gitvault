use gitvault_core::auth::{Action, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemRulesets};
use gitvault_core::refs::RefName;
use gitvault_wikis::memory::{MemWikiObjects, MemWikiStore};
use gitvault_wikis::page::PageFormat;
use gitvault_wikis::policy::{ContentActor, WikiSettings};
use gitvault_wikis::ports::{CommitIdentity, WikiRepo, DEFAULT_REF};
use gitvault_wikis::service::{initialize_wiki, WikiContext, WikiError, WikiService};

const OWNER: u64 = 1;
const PUSHER: u64 = 2;
const READER: u64 = 3;
const STRANGER: u64 = 4;

struct World {
    refs: MemRefs,
    tx: MemDb,
    reconcile: MemReconcile,
    authz: MemGrants,
    protections: MemProtections,
    hooks: MemHooks,
    rulesets: MemRulesets,
    objects: MemWikiObjects,
    store: MemWikiStore,
}

type Svc<'a> = WikiService<
    'a,
    MemRefs,
    MemDb,
    MemReconcile,
    MemGrants,
    MemProtections,
    MemHooks,
    MemRulesets,
    MemWikiObjects,
    MemWikiObjects,
    MemWikiStore,
>;

impl World {
    fn new() -> Self {
        let authz = MemGrants::default();
        let parent = RepoId::new(10).unwrap();
        for a in [Action::ReadRefs, Action::WriteRef, Action::AdminRepo] {
            authz.grant(OWNER, a, parent);
        }
        authz.grant(PUSHER, Action::ReadRefs, parent);
        authz.grant(PUSHER, Action::WriteRef, parent);
        authz.grant(READER, Action::ReadRefs, parent);
        Self {
            refs: MemRefs::default(),
            tx: MemDb::default(),
            reconcile: MemReconcile::default(),
            authz,
            protections: MemProtections::default(),
            hooks: MemHooks::default(),
            rulesets: MemRulesets::default(),
            objects: MemWikiObjects::default(),
            store: MemWikiStore::new(1_000_000),
        }
    }

    fn svc(&self) -> Svc<'_> {
        WikiService {
            refs: &self.refs,
            tx: &self.tx,
            reconcile: &self.reconcile,
            authz: &self.authz,
            protections: &self.protections,
            hooks: &self.hooks,
            rulesets: &self.rulesets,
            reader: &self.objects,
            writer: &self.objects,
            store: &self.store,
        }
    }
}

fn ctx(world_writable: bool, public: bool) -> WikiContext {
    WikiContext {
        repo: WikiRepo { parent: RepoId::new(10).unwrap(), wiki: RepoId::new(1_000_010).unwrap() },
        settings: WikiSettings { has_wiki: true, world_writable_wiki: world_writable },
        repo_public: public,
        repo_owner_id: OWNER,
        archived: false,
        spam_checks: true,
        now: 1_700_000_000,
    }
}

fn actor(id: u64) -> ContentActor {
    ContentActor { id, has_primary_email: true, ..Default::default() }
}

fn me(name: &str) -> CommitIdentity {
    CommitIdentity { name: name.into(), email: format!("{name}@example.com"), time: 1_700_000_000 }
}

#[tokio::test]
async fn create_edit_rename_delete_and_history() {
    let w = World::new();
    let row = initialize_wiki(&w.store, &w.objects, RepoId::new(10).unwrap(), true).await.unwrap().unwrap();
    assert!(w.objects.initialized(row.repo.wiki));
    let svc = w.svc();
    let c = ctx(false, true);
    let p = Principal::actor(PUSHER);

    let home = svc.create(&c, &p, &actor(PUSHER), &me("pusher"), "Home", PageFormat::Markdown, "hi\r\nthere", None).await.unwrap();
    assert_eq!(home.path, "Home.md");
    let head = w.refs.get(c.repo.wiki, &RefName::new(DEFAULT_REF).unwrap()).unwrap();
    assert_eq!(w.objects.message(&head).as_deref(), Some("Created Home (markdown)"));
    assert_eq!(svc.read(&c, &home).await.unwrap(), b"hi\nthere");
    assert_eq!(w.store.row(c.repo.parent).unwrap().cache_version, 1);

    let err = svc.create(&c, &p, &actor(PUSHER), &me("pusher"), "home", PageFormat::Textile, "x", None).await.unwrap_err();
    assert_eq!(err.message(), "Cannot create page, the name already exists.");

    let page = svc
        .create(&c, &p, &actor(PUSHER), &me("pusher"), "Setup guide", PageFormat::Markdown, "v1", Some("first"))
        .await
        .unwrap();
    assert_eq!(page.path, "Setup-guide.md");
    assert_eq!(page.title(), "Setup guide");
    assert!(svc.find(&c, "setup guide").await.unwrap().is_some());

    let page = svc
        .update(&c, &p, &actor(PUSHER), &me("pusher"), &page, Some("Setup guide"), "v2", Some(PageFormat::Asciidoc), None)
        .await
        .unwrap();
    assert_eq!(page.path, "Setup-guide.asciidoc");
    let head = svc.head(&c).await.unwrap().unwrap();
    assert_eq!(w.objects.message(&head).as_deref(), Some("Updated Setup guide (markdown => asciidoc)"));
    assert_eq!(w.objects.paths(&head), ["Home.md", "Setup-guide.asciidoc"]);

    let err = svc
        .update(&c, &p, &actor(PUSHER), &me("pusher"), &page, Some("Home"), "x", Some(PageFormat::Markdown), None)
        .await
        .unwrap_err();
    assert_eq!(err.message(), "Cannot rename, target already exists.");

    let history = svc.history(&c, &page, 0, 10).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].message, "Updated Setup guide (markdown => asciidoc)");

    svc.remove(&c, &p, &actor(PUSHER), &me("pusher"), &page, None).await.unwrap();
    let head = svc.head(&c).await.unwrap().unwrap();
    assert_eq!(w.objects.message(&head).as_deref(), Some("Destroyed Setup guide (asciidoc)"));
    assert_eq!(svc.pages(&c).await.unwrap().pages.len(), 1);
}

#[tokio::test]
async fn permissions_follow_the_wiki_rules() {
    let w = World::new();
    let svc = w.svc();
    let closed = ctx(false, true);
    let err = svc
        .create(&closed, &Principal::actor(READER), &actor(READER), &me("r"), "Page", PageFormat::Markdown, "x", None)
        .await
        .unwrap_err();
    assert!(matches!(err, WikiError::Forbidden));
    assert_eq!(err.message(), "You do not have permission to update this wiki.");

    // Open wiki on a public repository: any signed-in user.
    let open = ctx(true, true);
    svc.create(&open, &Principal::actor(STRANGER), &actor(STRANGER), &me("s"), "Page", PageFormat::Markdown, "x", None)
        .await
        .unwrap();
    // Open wiki on a private repository: readers, not strangers.
    let private = ctx(true, false);
    let err = svc
        .create(&private, &Principal::actor(STRANGER), &actor(STRANGER), &me("s"), "Other", PageFormat::Markdown, "x", None)
        .await
        .unwrap_err();
    assert!(matches!(err, WikiError::Forbidden));
    svc.create(&private, &Principal::actor(READER), &actor(READER), &me("r"), "Other", PageFormat::Markdown, "x", None)
        .await
        .unwrap();
    assert!(!svc.writable(&open, &Principal::Anonymous));
}

#[tokio::test]
async fn content_checks_and_archived() {
    let w = World::new();
    let svc = w.svc();
    let c = ctx(true, true);
    let p = Principal::actor(STRANGER);
    let spammy = ContentActor { spammy: true, ..actor(STRANGER) };
    let err = svc.create(&c, &p, &spammy, &me("s"), "Page", PageFormat::Markdown, "x", None).await.unwrap_err();
    assert_eq!(err.message(), "Spammy users cannot create wiki pages they don't own");
    let blocked = ContentActor { blocked_by_owner: true, ..actor(STRANGER) };
    let err = svc.create(&c, &p, &blocked, &me("s"), "Page", PageFormat::Markdown, "x", None).await.unwrap_err();
    assert_eq!(err.message(), "Users cannot edit repositories owned by users who have blocked them");
    let no_email = ContentActor { has_primary_email: false, ..actor(STRANGER) };
    let err = svc.create(&c, &p, &no_email, &me("s"), "Page", PageFormat::Markdown, "x", None).await.unwrap_err();
    assert_eq!(err.message(), "User has no primary email address");
    let long = "x".repeat(2_001);
    let err = svc.create(&c, &p, &actor(STRANGER), &me("s"), &long, PageFormat::Markdown, "x", None).await.unwrap_err();
    assert_eq!(err.message(), "Page titles may not be longer than 2,000 characters");
    let archived = WikiContext { archived: true, ..c };
    let err = svc.create(&archived, &p, &actor(STRANGER), &me("s"), "Page", PageFormat::Markdown, "x", None).await.unwrap_err();
    assert!(matches!(err, WikiError::NotFound));
}

#[tokio::test]
async fn hooks_can_refuse_wiki_writes() {
    let w = World::new();
    w.hooks.reject_when_name_contains("master", "no wiki edits today");
    let svc = w.svc();
    let c = ctx(false, true);
    let err = svc
        .create(&c, &Principal::actor(OWNER), &actor(OWNER), &me("o"), "Page", PageFormat::Markdown, "x", None)
        .await
        .unwrap_err();
    assert!(matches!(err, WikiError::Write(_)), "{err:?}");
    assert!(svc.head(&c).await.unwrap().is_none());
}

#[tokio::test]
async fn failed_init_rolls_back_the_row() {
    let w = World::new();
    *w.objects.fail_init.lock().unwrap() = true;
    assert!(initialize_wiki(&w.store, &w.objects, RepoId::new(10).unwrap(), true).await.is_err());
    assert!(w.store.row(RepoId::new(10).unwrap()).is_none());
    assert!(initialize_wiki(&w.store, &w.objects, RepoId::new(10).unwrap(), false).await.unwrap().is_none());
}
