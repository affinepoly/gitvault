use gitvault_core::ids::RepoId;
use gitvault_migrations::export::facts::*;
use gitvault_migrations::export::{collect, export, ExportSettings};
use gitvault_migrations::job::run_export;
use gitvault_migrations::memory::{MemArchives, MemExportSource, MemMigrationRepos, MemMigrationStore};
use gitvault_migrations::ports::{ArchiveStorage, MigrationStore};
use gitvault_migrations::tar::{read_tar_gz, Entry};
use gitvault_migrations::{ExportOptions, Migration, MigrationError, MigrationState, NewMigration, Owner, OwnerKind};
use gitvault_orgs::{OrgId, Organization, UserId};
use gitvault_repos::model::{AccountKind, NetworkId, Repository, Visibility};
use gitvault_users::{AccountType, User};
use serde_json::Value;

const ORG: u64 = 1;
const MONA: u64 = 10;
const HUBOT: u64 = 11;

fn rid() -> RepoId {
    RepoId::new(5).unwrap()
}

fn repo() -> Repository {
    Repository {
        id: rid(),
        owner_id: ORG,
        owner_login: "acme".into(),
        owner_kind: AccountKind::Organization,
        name: "widgets".into(),
        description: Some("Widgets".into()),
        homepage: None,
        visibility: Visibility::Private,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: NetworkId(5),
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        pushed_at: None,
    }
}

fn user(id: u64, login: &str) -> UserFacts {
    let mut u = UserFacts::from_user(&User::new(gitvault_users::UserId(id), login, AccountType::User), &[], "gv.test");
    u.avatar_url = format!("https://avatars.gv.test/u/{id}");
    u.created_at = 1_600_000_000;
    u
}

fn source() -> MemExportSource {
    let mut org = Organization::new(OrgId(ORG), "acme", UserId(MONA));
    org.add_member(UserId(HUBOT), gitvault_orgs::MemberRole::Member).unwrap();
    let mut s = MemExportSource {
        users: vec![user(MONA, "mona"), user(HUBOT, "hubot")],
        organizations: vec![OrganizationFacts::from_org(&org, "gv.test")],
        ..Default::default()
    };
    let mut r = RepositoryFacts::from_repo(repo());
    r.labels.push(LabelFacts { id: 70, name: "bug".into(), color: "d73a4a".into(), description: None, created_at: 0 });
    r.collaborators.push((HUBOT, "write".into()));
    s.repositories.push(r);
    let mut team = TeamFacts::from_team(&gitvault_orgs::Team::new(gitvault_orgs::TeamId(30), OrgId(ORG), "Core"));
    team.slug = "core".into();
    team.members.push((HUBOT, true));
    s.teams.push(team);
    s.milestones.push(MilestoneFacts {
        id: 80,
        repo: rid(),
        number: 1,
        created_by: Some(MONA),
        title: "v1".into(),
        description: None,
        state: "open".into(),
        due_on: None,
        created_at: 0,
        updated_at: 0,
        closed_at: None,
    });
    let issue = IssueFacts {
        id: 100,
        repo: rid(),
        number: 1,
        pull_request_id: None,
        user_id: Some(HUBOT),
        title: "Broken".into(),
        body: Some("It broke".into()),
        assignees: vec![MONA],
        milestone_id: Some(80),
        label_ids: vec![70],
        reactions: vec![ReactionFacts { user_id: MONA, content: "+1".into(), subject_type: "Issue".into(), created_at: 0 }],
        closed_at: None,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_100,
    };
    s.issues.push(issue.clone());
    let pr_issue = IssueFacts { id: 101, number: 2, pull_request_id: Some(200), title: "Fix".into(), ..issue };
    s.pull_requests.push(PullRequestFacts {
        id: 200,
        issue: pr_issue,
        base: BranchFacts { ref_name: "main".into(), sha: "a".repeat(40), user_id: Some(ORG), repo_id: Some(rid()) },
        head: BranchFacts { ref_name: "fix".into(), sha: "b".repeat(40), user_id: Some(ORG), repo_id: Some(rid()) },
        review_requests: vec![],
        close_issue_references: vec![],
        work_in_progress: false,
        merged_at: None,
        merge_commit_sha: None,
    });
    s.reviews.push(ReviewFacts {
        id: 300,
        pull_request_id: 200,
        user_id: Some(MONA),
        body: None,
        head_sha: "b".repeat(40),
        formatter: Some("markdown".into()),
        state: "approved".into(),
        reactions: vec![],
        created_at: 0,
        submitted_at: Some(0),
    });
    s.issue_comments.push(IssueCommentFacts {
        id: 400,
        issue_id: 101,
        user_id: Some(MONA),
        body: "LGTM".into(),
        formatter: Some("markdown".into()),
        reactions: vec![],
        created_at: 0,
    });
    s.releases.push(ReleaseFacts {
        id: 500,
        repo: rid(),
        author_id: Some(MONA),
        name: Some("One".into()),
        tag_name: "v1".into(),
        body: None,
        state: "published".into(),
        pending_tag: None,
        prerelease: false,
        target_commitish: "main".into(),
        assets: vec![ReleaseAssetFacts {
            uploader_id: Some(MONA),
            name: "bin.zip".into(),
            content_type: "application/zip".into(),
            size: 3,
            guid: "asset-1".into(),
            state: "uploaded".into(),
            label: None,
        }],
        reactions: vec![],
        mention_user_ids: None,
        published_at: Some(0),
        created_at: 0,
    });
    s.attachments.push((
        rid(),
        AttachmentFacts {
            id: 600,
            target: AttachmentTarget::IssueComment(400),
            attacher_id: Some(MONA),
            url: "https://gv.test/user-attachments/assets/att-1".into(),
            legacy_url: None,
            asset_guid: "att-1".into(),
            asset_name: "shot.png".into(),
            asset_content_type: "image/png".into(),
            created_at: 0,
        },
    ));
    s.protected_branches.push(ProtectedBranchFacts {
        id: 700,
        repo: Some(rid()),
        name: "main".into(),
        creator_id: Some(MONA),
        pull_request_reviews_enforcement_level: "non_admins".into(),
        required_status_checks_enforcement_level: "off".into(),
        required_approving_review_count: 1,
        ..Default::default()
    });
    s.git.push((rid(), false, vec![Entry::new("HEAD", b"ref: refs/heads/main\n".to_vec())]));
    s.assets.insert("asset-1".into(), b"zip".to_vec());
    s.assets.insert("att-1".into(), b"png".to_vec());
    s.admins.push((MONA, ORG));
    s
}

fn migration(options: ExportOptions) -> Migration {
    Migration {
        id: 1,
        guid: "guid-1".into(),
        owner: Owner { id: ORG, login: "acme".into(), kind: OwnerKind::Organization, trade_restricted: false },
        creator_id: MONA,
        state: MigrationState::Pending,
        options,
        repository_ids: vec![rid()],
        file: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn settings() -> ExportSettings {
    ExportSettings { web_base: "https://gv.test".into(), gitvault_sha: "deadbeef".into() }
}

fn json(entries: &[Entry], path: &str) -> Value {
    let e = entries.iter().find(|e| e.path == path).unwrap_or_else(|| panic!("missing {path}"));
    serde_json::from_slice(&e.data).unwrap()
}

#[tokio::test]
async fn full_archive_layout_and_records() {
    let out = export(&source(), &migration(ExportOptions::default()), &settings(), MONA).await.unwrap();
    let entries = read_tar_gz(&out.archive).unwrap();
    let mut paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "attachments/att-1/shot.png",
            "attachments_000001.json",
            "issue_comments_000001.json",
            "issues_000001.json",
            "milestones_000001.json",
            "organizations_000001.json",
            "protected_branches_000001.json",
            "pull_request_reviews_000001.json",
            "pull_requests_000001.json",
            "releases/asset-1/bin.zip",
            "releases_000001.json",
            "repositories/acme/widgets.git/HEAD",
            "repositories_000001.json",
            "schema.json",
            "teams_000001.json",
            "users_000001.json",
        ]
    );
    assert_eq!(json(&entries, "schema.json"), serde_json::json!({"version": "1.1.0", "gitvault_sha": "deadbeef"}));
    let schema = entries.iter().find(|e| e.path == "schema.json").unwrap();
    assert_eq!(String::from_utf8_lossy(&schema.data), r#"{"version":"1.1.0","gitvault_sha":"deadbeef"}"#);

    // Key order and content of an issue comment on a pull request.
    let comments = entries.iter().find(|e| e.path == "issue_comments_000001.json").unwrap();
    assert_eq!(
        String::from_utf8_lossy(&comments.data),
        r#"[
  {
    "type": "issue_comment",
    "url": "https://gv.test/acme/widgets/pull/2#issuecomment-400",
    "pull_request": "https://gv.test/acme/widgets/pull/2",
    "user": "https://gv.test/mona",
    "body": "LGTM",
    "formatter": "markdown",
    "reactions": [],
    "created_at": "1970-01-01T00:00:00Z"
  }
]"#
    );

    let issues = json(&entries, "issues_000001.json");
    assert_eq!(issues[0]["url"], "https://gv.test/acme/widgets/issues/1");
    assert_eq!(issues[0]["assignee"], "https://gv.test/mona");
    assert_eq!(issues[0]["milestone"], "https://gv.test/acme/widgets/milestones/1");
    assert_eq!(issues[0]["labels"][0], "https://gv.test/acme/widgets/labels/bug");
    assert_eq!(issues[0]["reactions"][0]["created_at"], "1970-01-01T00:00:00.000Z");

    let repos = json(&entries, "repositories_000001.json");
    assert_eq!(repos[0]["git_url"], "tarball://root/repositories/acme/widgets.git");
    assert_eq!(repos[0]["owner"], "https://gv.test/acme");
    assert_eq!(repos[0]["collaborators"][0]["user"], "https://gv.test/hubot");
    assert!(repos[0].get("wiki_url").is_none());

    let users = json(&entries, "users_000001.json");
    let logins: Vec<_> = users.as_array().unwrap().iter().map(|u| u["login"].as_str().unwrap()).collect();
    assert_eq!(logins, ["hubot", "mona"]);
    // Not the owner: only the stealth address.
    assert_eq!(users[1]["emails"][0]["address"], "10+mona@users.noreply.gv.test");
    assert_eq!(users[1]["billing_plan"], Value::Null);

    let orgs = json(&entries, "organizations_000001.json");
    assert_eq!(orgs[0]["members"].as_array().unwrap().len(), 2);
    assert_eq!(orgs[0]["owners_team"], Value::Null);

    let teams = json(&entries, "teams_000001.json");
    assert_eq!(teams[0]["url"], "https://gv.test/orgs/acme/teams/core");
    assert_eq!(teams[0]["members"][0], serde_json::json!({"user": "https://gv.test/hubot", "role": "maintainer"}));

    let pb = json(&entries, "protected_branches_000001.json");
    assert_eq!(pb[0]["url"], "https://gv.test/acme/widgets/settings/branches/main");
    assert_eq!(pb[0]["requires_approving_reviews"], true);
    assert_eq!(pb[0]["allows_force_pushes"], true);

    let att = json(&entries, "attachments_000001.json");
    assert_eq!(att[0]["issue_comment"], "https://gv.test/acme/widgets/pull/2#issuecomment-400");
    assert_eq!(att[0]["asset_url"], "tarball://root/attachments/att-1/shot.png");

    let rel = json(&entries, "releases_000001.json");
    assert_eq!(rel[0]["url"], "https://gv.test/acme/widgets/releases/tag/v1");
    assert_eq!(rel[0]["release_assets"][0]["asset_url"], "tarball://root/releases/asset-1/bin.zip");
    assert!(rel[0].get("mentions").is_none());

    let reviews = json(&entries, "pull_request_reviews_000001.json");
    assert_eq!(reviews[0]["url"], "https://gv.test/acme/widgets/pull/2/files#pullrequestreview-300");
    assert_eq!(out.counts.get("user"), 2);
}

#[tokio::test]
async fn exclusions() {
    let opts = ExportOptions { exclude_attachments: true, exclude_releases: true, exclude_git_data: true, ..Default::default() };
    let out = export(&source(), &migration(opts), &settings(), MONA).await.unwrap();
    let entries = read_tar_gz(&out.archive).unwrap();
    assert!(!entries.iter().any(|e| e.path.starts_with("attachments") || e.path.starts_with("releases") || e.path.starts_with("repositories/")));
    assert_eq!(json(&entries, "schema.json")["version"], "1.0.1");
    // Without git data, organization members and teams are not collected.
    assert!(!entries.iter().any(|e| e.path.starts_with("teams_")));

    let meta = collect(&source(), &migration(ExportOptions { exclude_metadata: true, ..Default::default() })).await.unwrap();
    assert_eq!(meta.repositories.len(), 1);
    assert!(meta.issues.is_empty() && meta.users.is_empty());
}

#[tokio::test]
async fn non_admin_actor_sees_no_members_or_hooks() {
    let out = export(&source(), &migration(ExportOptions::default()), &settings(), HUBOT).await.unwrap();
    let entries = read_tar_gz(&out.archive).unwrap();
    assert_eq!(json(&entries, "organizations_000001.json")[0]["members"], serde_json::json!([]));
}

#[tokio::test]
async fn empty_migration() {
    let mut m = migration(ExportOptions::default());
    m.owner.id = 999;
    m.repository_ids.clear();
    assert_eq!(export(&source(), &m, &settings(), MONA).await.unwrap_err(), MigrationError::EmptyMigration);
}

#[tokio::test]
async fn export_job_states_and_lock() {
    let store = MemMigrationStore::default();
    let repos = MemMigrationRepos::default();
    repos.insert(repo());
    let archives = MemArchives::new("https://storage.test");
    let m = store
        .insert(NewMigration {
            guid: "g1".into(),
            owner: migration(ExportOptions::default()).owner,
            creator_id: MONA,
            options: ExportOptions { lock_repositories: true, ..Default::default() },
            repository_ids: vec![rid()],
            now: 10,
        })
        .await
        .unwrap();
    let done = run_export(&store, &repos, &source(), &archives, &settings(), m, 20).await.unwrap();
    assert_eq!(done.state, MigrationState::Exported);
    assert!(done.has_archive_url());
    assert!(repos.is_locked(rid()));
    let bytes = archives.read(done.file.as_ref().unwrap()).await.unwrap().unwrap();
    assert!(!read_tar_gz(&bytes).unwrap().is_empty());
    assert_eq!(store.get(ORG, done.id).await.unwrap().unwrap().state, MigrationState::Exported);

    // An empty export fails the migration.
    let mut owner = migration(ExportOptions::default()).owner;
    owner.id = 999;
    let m = store
        .insert(NewMigration { guid: "g2".into(), owner, creator_id: MONA, options: ExportOptions::default(), repository_ids: vec![], now: 30 })
        .await
        .unwrap();
    let err = run_export(&store, &repos, &source(), &archives, &settings(), m.clone(), 40).await.unwrap_err();
    assert_eq!(err, MigrationError::EmptyMigration);
    assert_eq!(store.get(999, m.id).await.unwrap().unwrap().state, MigrationState::Failed);
}
