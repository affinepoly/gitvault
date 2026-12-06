//! Export: collect a migration's models (`ExportPreparer`,
//! `lib/github/migrator/export_preparer.rb`), serialize them
//! (`Exporter`, `exporter.rb`) and package the archive.
//!
//! Archive layout (`exporter.rb:249-262`, `*_archiver.rb`):
//!
//! ```text
//! schema.json                         {"version":..,"gitvault_sha":..}
//! <model>s_000001.json                pretty JSON arrays, 100 per file (attachments 50)
//! repositories/<owner>/<name>.git/    bare repository
//! repositories/<owner>/<name>.wiki.git/
//! attachments/<asset guid>/<name>
//! releases/<asset guid>/<name>
//! ```
//!
//! Models are written in `MIGRATABLE_MODELS` order. Not exported yet:
//! bots, repository advisories, projects, review threads and comments,
//! commit comments, issue events, repository files and discussions.

pub mod facts;
pub mod records;
pub mod serialize;

use std::collections::{HashMap, HashSet};

use gitvault_core::ids::RepoId;
use serde::Serialize;

use crate::error::MigrationError;
use crate::migration::{Migration, OwnerKind};
use crate::ports::ExportSource;
use crate::schema;
use crate::tar::{write_tar_gz, Entry};
use crate::urls::ModelUrls;

use facts::*;
use serialize::{SerializeContext, UrlIndex};

/// `Exporter::METADATA_BATCH_SIZE`.
pub const METADATA_BATCH_SIZE: usize = 100;
/// `Exporter::CUSTOM_METADATA_BATCH_SIZE` (attachments, repository files).
pub const CUSTOM_METADATA_BATCH_SIZE: usize = 50;

/// Deployment facts the exporter needs.
#[derive(Clone, Debug)]
pub struct ExportSettings {
    /// `GitVault.url`.
    pub web_base: String,
    /// `GitVault.current_sha`, written to `schema.json`.
    pub gitvault_sha: String,
}

/// The models of one export, loaded through the read port.
#[derive(Clone, Debug, Default)]
pub struct ExportSet {
    pub users: Vec<UserFacts>,
    pub organizations: Vec<OrganizationFacts>,
    pub repositories: Vec<RepositoryFacts>,
    pub teams: Vec<TeamFacts>,
    pub protected_branches: Vec<ProtectedBranchFacts>,
    pub milestones: Vec<MilestoneFacts>,
    pub issues: Vec<IssueFacts>,
    pub pull_requests: Vec<PullRequestFacts>,
    pub reviews: Vec<ReviewFacts>,
    pub issue_comments: Vec<IssueCommentFacts>,
    pub attachments: Vec<AttachmentFacts>,
    pub releases: Vec<ReleaseFacts>,
}

impl ExportSet {
    pub fn is_empty(&self) -> bool {
        self.users.is_empty() && self.organizations.is_empty() && self.repositories.is_empty()
    }
}

/// Ordered, de-duplicated ids (`MigratableResourceExportBuilder#add` ignores
/// repeats).
#[derive(Default)]
struct Ids {
    seen: HashSet<u64>,
    order: Vec<u64>,
}

impl Ids {
    fn add(&mut self, id: Option<u64>) {
        if let Some(id) = id {
            if self.seen.insert(id) {
                self.order.push(id);
            }
        }
    }
}

/// Parents, each followed by its descendants depth first; all teams in
/// source order when none is a root (`add_owner_teams_and_members`).
fn order_teams(teams: Vec<TeamFacts>) -> Vec<TeamFacts> {
    fn visit(t: &TeamFacts, all: &[TeamFacts], out: &mut Vec<TeamFacts>) {
        out.push(t.clone());
        for c in all.iter().filter(|c| c.parent_id == Some(t.id)) {
            visit(c, all, out);
        }
    }
    let roots: Vec<&TeamFacts> = teams.iter().filter(|t| t.parent_id.is_none()).collect();
    if roots.is_empty() {
        return teams;
    }
    let mut out = Vec::new();
    for r in roots {
        visit(r, &teams, &mut out);
    }
    out
}

/// `ExportPreparer#call` for every repository, plus the owner
/// (`Migrator::Api#run`), loaded through the port.
pub async fn collect<S: ExportSource>(source: &S, migration: &Migration) -> Result<ExportSet, MigrationError> {
    let o = migration.options;
    let owner = &migration.owner;
    let mut set = ExportSet::default();
    let mut users = Ids::default();
    let mut team_ids = HashSet::new();

    let add_org = |set: &mut ExportSet, org: OrganizationFacts| {
        if !set.organizations.iter().any(|x| x.id == org.id) {
            set.organizations.push(org);
        }
    };

    // `add_user_to_export(owner)`.
    match owner.kind {
        OwnerKind::User => users.add(Some(owner.id)),
        OwnerKind::Organization => {
            if let Some(org) = source.organization(owner.id).await? {
                add_org(&mut set, org);
            }
        }
    }

    let mut add_teams = |set: &mut ExportSet, users: &mut Ids, teams: Vec<TeamFacts>| {
        for t in order_teams(teams) {
            if team_ids.insert(t.id) {
                for (u, _) in &t.members {
                    users.add(Some(*u));
                }
                set.teams.push(t);
            }
        }
    };

    if o.org_metadata_only && owner.is_organization() {
        if let Some(org) = set.organizations.first() {
            for m in &org.members {
                users.add(Some(m.user_id));
            }
        }
        let teams = source.teams(owner.id).await?;
        add_teams(&mut set, &mut users, teams);
    }

    for id in &migration.repository_ids {
        let Some(repo) = source.repository(*id).await? else { continue };
        let repo_id = repo.repo.id;
        let collaborators: Vec<u64> = repo.collaborators.iter().map(|c| c.0).collect();
        set.repositories.push(repo);
        if o.exclude_metadata {
            continue;
        }
        for u in collaborators {
            users.add(Some(u));
        }
        if !o.exclude_git_data && owner.is_organization() {
            if let Some(org) = set.organizations.iter().find(|x| x.id == owner.id) {
                for m in &org.members {
                    users.add(Some(m.user_id));
                }
            }
            let teams = source.teams(owner.id).await?;
            add_teams(&mut set, &mut users, teams);
        }
        for p in source.protected_branches(repo_id).await? {
            users.add(p.creator_id);
            set.protected_branches.push(p);
        }
        for m in source.milestones(repo_id).await? {
            users.add(m.created_by);
            set.milestones.push(m);
        }
        for i in source.issues(repo_id).await? {
            users.add(i.user_id);
            set.issues.push(i);
        }
        for p in source.pull_requests(repo_id).await? {
            users.add(p.issue.user_id);
            set.pull_requests.push(p);
        }
        for r in source.reviews(repo_id).await? {
            users.add(r.user_id);
            set.reviews.push(r);
        }
        for p in &set.pull_requests {
            for rr in p.review_requests.iter().filter(|r| r.reviewer_type == "User") {
                users.add(Some(rr.reviewer_id));
            }
        }
        for c in source.issue_comments(repo_id).await? {
            users.add(c.user_id);
            set.issue_comments.push(c);
        }
        if !o.exclude_releases {
            for r in source.releases(repo_id).await? {
                users.add(r.author_id);
                set.releases.push(r);
            }
        }
        if !o.exclude_attachments {
            for a in source.attachments(repo_id).await? {
                users.add(a.attacher_id);
                set.attachments.push(a);
            }
        }
    }

    for id in users.order {
        if set.organizations.iter().any(|x| x.id == id) {
            continue;
        }
        if let Some(u) = source.user(id).await? {
            set.users.push(u);
        }
    }
    Ok(set)
}

/// URLs for every model in the set.
pub fn index(urls: &ModelUrls, set: &ExportSet) -> UrlIndex {
    let mut idx = UrlIndex::default();
    for u in &set.users {
        let url = match &u.mannequin_source_login {
            Some(src) => Some(urls.mannequin(src)),
            None => urls.user(&u.login, u.ghost),
        };
        idx.users.insert(u.id, url);
    }
    for o in &set.organizations {
        idx.orgs.insert(o.id, urls.user(&o.login, false).unwrap_or_default());
        idx.org_logins.insert(o.id, o.login.clone());
    }
    for r in &set.repositories {
        idx.repos.insert(r.repo.id, urls.repository(&r.repo.owner_login, &r.repo.name));
    }
    for t in &set.teams {
        if let Some(login) = idx.org_logins.get(&t.org_id) {
            idx.teams.insert(t.id, urls.team(login, &t.slug));
        }
    }
    let repo_url = |idx: &UrlIndex, id: RepoId| idx.repos.get(&id).cloned();
    for m in &set.milestones {
        if let Some(r) = repo_url(&idx, m.repo) {
            idx.milestones.insert(m.id, ModelUrls::milestone(&r, m.number));
        }
    }
    for r in &set.repositories {
        let base = idx.repos[&r.repo.id].clone();
        for l in &r.labels {
            idx.labels.insert(l.id, ModelUrls::label(&base, &l.name));
        }
    }
    for p in &set.pull_requests {
        if let Some(r) = repo_url(&idx, p.issue.repo) {
            let url = ModelUrls::pull_request(&r, p.issue.number);
            // An issue backing a pull request has the pull request's URL.
            idx.issues.insert(p.issue.id, url.clone());
            idx.pulls.insert(p.id, url);
        }
    }
    for i in &set.issues {
        if let Some(r) = repo_url(&idx, i.repo) {
            idx.issues.entry(i.id).or_insert_with(|| ModelUrls::issue(&r, i.number));
        }
    }
    for c in &set.issue_comments {
        if let Some(u) = idx.issues.get(&c.issue_id).cloned() {
            idx.comments.insert(c.id, ModelUrls::issue_comment(&u, c.id));
        }
    }
    for r in &set.reviews {
        if let Some(u) = idx.pulls.get(&r.pull_request_id).cloned() {
            idx.reviews.insert(r.id, ModelUrls::review(&u, r.id));
        }
    }
    idx
}

/// Writes `records` as `<plural>_NNNNNN.json` files (`JSON.pretty_generate`).
fn batches<T: Serialize>(out: &mut Vec<Entry>, plural: &str, records: &[T], size: usize) -> Result<(), MigrationError> {
    for (i, chunk) in records.chunks(size).enumerate() {
        let json = serde_json::to_string_pretty(chunk).map_err(|e| MigrationError::ExportFailure(e.to_string()))?;
        out.push(Entry::new(format!("{plural}_{:06}.json", i + 1), json.into_bytes()));
    }
    Ok(())
}

/// Per-model counts (`MigrationReporter.migrator_result`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportCounts(pub Vec<(&'static str, usize)>);

impl ExportCounts {
    pub fn get(&self, model: &str) -> usize {
        self.0.iter().find(|(m, _)| *m == model).map_or(0, |(_, n)| *n)
    }
}

/// The archive's files, before packaging.
pub async fn archive_entries<S: ExportSource>(
    source: &S,
    migration: &Migration,
    set: &ExportSet,
    settings: &ExportSettings,
    actor_id: u64,
) -> Result<(Vec<Entry>, ExportCounts), MigrationError> {
    if set.is_empty() {
        return Err(MigrationError::EmptyMigration);
    }
    let o = migration.options;
    let urls = ModelUrls::new(settings.web_base.clone());
    let ctx = SerializeContext {
        urls: urls.clone(),
        owner: migration.owner.clone(),
        actor_can_admin_owner: source.can_admin(actor_id, &migration.owner).await?,
        org_metadata_only: o.org_metadata_only,
    };
    let idx = index(&urls, set);
    let pull_request_of: HashMap<u64, u64> = set.pull_requests.iter().map(|p| (p.issue.id, p.id)).collect();

    let mut out = Vec::new();
    let mut counts = Vec::new();
    macro_rules! model {
        ($name:literal, $plural:literal, $records:expr, $size:expr) => {{
            let records: Vec<_> = $records;
            counts.push(($name, records.len()));
            batches(&mut out, $plural, &records, $size)?;
        }};
    }
    let b = METADATA_BATCH_SIZE;
    model!("user", "users", set.users.iter().map(|u| serialize::user(&ctx, &idx, u)).collect(), b);
    model!("organization", "organizations", set.organizations.iter().map(|x| serialize::organization(&ctx, &idx, x)).collect(), b);
    if o.org_metadata_only {
        model!("repository", "repositories", set.repositories.iter().map(|r| serialize::repository_stub(&idx, r)).collect(), b);
    } else {
        model!("repository", "repositories", set.repositories.iter().map(|r| serialize::repository(&idx, r)).collect(), b);
    }
    model!("team", "teams", set.teams.iter().map(|t| serialize::team(&ctx, &idx, t)).collect(), b);
    model!("protected_branch", "protected_branches", set.protected_branches.iter().map(|p| serialize::protected_branch(&idx, p)).collect(), b);
    model!("milestone", "milestones", set.milestones.iter().map(|m| serialize::milestone(&idx, m)).collect(), b);
    model!("issue", "issues", set.issues.iter().map(|i| serialize::issue(&idx, i)).collect(), b);
    model!("pull_request", "pull_requests", set.pull_requests.iter().map(|p| serialize::pull_request(&idx, p)).collect(), b);
    model!("pull_request_review", "pull_request_reviews", set.reviews.iter().map(|r| serialize::review(&idx, r)).collect(), b);
    model!(
        "issue_comment",
        "issue_comments",
        set.issue_comments.iter().map(|c| serialize::issue_comment(&idx, &pull_request_of, c)).collect(),
        b
    );
    model!(
        "attachment",
        "attachments",
        set.attachments.iter().map(|a| serialize::attachment(&idx, &pull_request_of, a)).collect(),
        CUSTOM_METADATA_BATCH_SIZE
    );
    model!("release", "releases", set.releases.iter().map(|r| serialize::release(&idx, r)).collect(), b);

    // Archivers; skipped for `org_metadata_only` (`exporter.rb:166-205`).
    if !o.org_metadata_only {
        if !o.exclude_git_data {
            for r in &set.repositories {
                let base = format!("repositories/{}/{}", r.repo.owner_login, r.repo.name);
                for f in source.git_files(r.repo.id, false).await? {
                    out.push(Entry::new(format!("{base}.git/{}", f.path), f.data));
                }
                if r.repo.has_wiki && r.wiki_exists {
                    for f in source.git_files(r.repo.id, true).await? {
                        out.push(Entry::new(format!("{base}.wiki.git/{}", f.path), f.data));
                    }
                }
            }
        }
        for a in &set.attachments {
            if let Some(bytes) = source.asset(&a.asset_guid).await? {
                out.push(Entry::new(format!("attachments/{}/{}", a.asset_guid, a.asset_name), bytes));
            }
        }
        for r in &set.releases {
            for asset in &r.assets {
                if let Some(bytes) = source.asset(&asset.guid).await? {
                    out.push(Entry::new(format!("releases/{}/{}", asset.guid, asset.name), bytes));
                }
            }
        }
    }

    let schema = records::SchemaRecord {
        version: schema::for_export(!set.attachments.is_empty()).into(),
        gitvault_sha: settings.gitvault_sha.clone(),
    };
    out.push(Entry::new("schema.json", serde_json::to_vec(&schema).map_err(|e| MigrationError::ExportFailure(e.to_string()))?));
    Ok((out, ExportCounts(counts)))
}

/// The finished export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportResult {
    /// The `.tar.gz` bytes.
    pub archive: Vec<u8>,
    pub counts: ExportCounts,
}

/// `GitVault.migrator.export(migration)`: collect, serialize, package.
pub async fn export<S: ExportSource>(
    source: &S,
    migration: &Migration,
    settings: &ExportSettings,
    actor_id: u64,
) -> Result<ExportResult, MigrationError> {
    let set = collect(source, migration).await?;
    let (entries, counts) = archive_entries(source, migration, &set, settings, actor_id).await?;
    Ok(ExportResult { archive: write_tar_gz(&entries)?, counts })
}
