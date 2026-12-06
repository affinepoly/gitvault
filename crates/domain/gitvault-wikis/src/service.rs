//! Reading and editing wiki pages (`PagesCollection#create`, `#find`,
//! `Page#update`, `#remove`, `#versions`, `WikiDependency#initialize_wiki`).
//!
//! A write is: content checks, the permission check, objects through
//! [`WikiObjectWriter`], then `refs/heads/master` through
//! [`UpdateRefService`] with [`WikiRefAuthorizer`], then `bump_wiki_caches`.

use gitvault_core::auth::{Authorizer, Principal};
use gitvault_core::error::{GitError, ServiceError, StorageError};
use gitvault_core::memory::FailClosedStatusChecks;
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, RefReader, RefStore, ReconcileQueue, RulesetStore, Transactional,
};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::service::UpdateRefService;

use crate::authz::WikiRefAuthorizer;
use crate::page::{self, PageFormat, WikiPage, MAX_TITLE_LENGTH};
use crate::policy::{self, ContentActor, WikiOperation, WikiSettings};
use crate::ports::*;

/// `Unsullied::Wiki::MAX_WIKI_FILES`
pub const MAX_WIKI_FILES: usize = 5_000;
/// The zero oid for a ref create.
const ZERO: &str = "0000000000000000000000000000000000000000";

/// Closed set of failures, with the legacy messages.
#[derive(Debug)]
pub enum WikiError {
    /// `TitleTooLongError`
    TitleTooLong,
    /// `DuplicatePageError` on create.
    Duplicate,
    /// `DuplicatePageError` on rename.
    RenameTargetExists,
    /// `UnwantedEditError`: blocked or content authorizer messages.
    UnwantedEdit(String),
    /// `Unsullied::Wiki::Error`
    NoPrimaryEmail,
    /// `WikisController`: "You do not have permission to update this wiki."
    Forbidden,
    /// Archived repositories, a missing wiki or page: 404.
    NotFound,
    /// The format is not an editable one.
    InvalidFormat,
    /// `WikisController#create`: "Name and body cannot be blank."
    Blank,
    /// The ref moved between read and write, or a hook refused it.
    Write(ServiceError),
    Git(GitError),
    Storage(StorageError),
}

impl WikiError {
    pub fn message(&self) -> String {
        match self {
            Self::TitleTooLong => "Page titles may not be longer than 2,000 characters".into(),
            Self::Duplicate => "Cannot create page, the name already exists.".into(),
            Self::RenameTargetExists => "Cannot rename, target already exists.".into(),
            Self::UnwantedEdit(m) => m.clone(),
            Self::NoPrimaryEmail => policy::NO_PRIMARY_EMAIL.into(),
            Self::Forbidden => "You do not have permission to update this wiki.".into(),
            Self::NotFound => "Not Found".into(),
            Self::InvalidFormat => "Unable to create page".into(),
            Self::Blank => "Name and body cannot be blank.".into(),
            Self::Write(e) => format!("{e:?}"),
            Self::Git(e) => format!("{e:?}"),
            Self::Storage(e) => format!("{e:?}"),
        }
    }
}

impl From<GitError> for WikiError {
    fn from(e: GitError) -> Self {
        Self::Git(e)
    }
}

impl From<StorageError> for WikiError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

/// The parent repository facts a wiki operation needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiContext {
    pub repo: WikiRepo,
    pub settings: WikiSettings,
    pub repo_public: bool,
    pub repo_owner_id: u64,
    pub archived: bool,
    /// `GitVault.spamminess_check_enabled?`
    pub spam_checks: bool,
    /// Unix seconds.
    pub now: i64,
}

/// Pages of one revision, split as `read_wiki_pages` does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageSet {
    pub pages: Vec<WikiPage>,
    /// By directory (`""` at the root); the last one listed wins.
    pub sidebars: Vec<(String, WikiPage)>,
    pub footers: Vec<(String, WikiPage)>,
}

impl PageSet {
    /// `each_entry`: pages, then sidebars, then footers, unique by path.
    pub fn entries(&self) -> Vec<&WikiPage> {
        let mut out: Vec<&WikiPage> = Vec::new();
        let all = self.pages.iter().chain(self.sidebars.iter().map(|x| &x.1)).chain(self.footers.iter().map(|x| &x.1));
        for p in all {
            if !out.iter().any(|q| q.path == p.path) {
                out.push(p);
            }
        }
        out
    }
}

/// Everything a wiki write touches. The core fields are the same ones
/// `UpdateRefService` takes; the authorizer is the *base* one.
pub struct WikiService<'a, R, T, Q, A: ?Sized, P, H, S, W, X, St> {
    pub refs: &'a R,
    pub tx: &'a T,
    pub reconcile: &'a Q,
    pub authz: &'a A,
    pub protections: &'a P,
    pub hooks: &'a H,
    pub rulesets: &'a S,
    pub reader: &'a W,
    pub writer: &'a X,
    pub store: &'a St,
}

impl<R, T, Q, A, P, H, S, W, X, St> WikiService<'_, R, T, Q, A, P, H, S, W, X, St>
where
    R: RefStore + RefReader,
    T: Transactional,
    Q: ReconcileQueue,
    A: Authorizer + ?Sized,
    P: ProtectionStore,
    H: PreReceiveHooks,
    S: RulesetStore,
    W: WikiReader,
    X: WikiObjectWriter,
    St: WikiStore,
{
    fn wiki_authz<'b>(&'b self, ctx: &WikiContext) -> WikiRefAuthorizer<'b, A> {
        WikiRefAuthorizer { base: self.authz, repo: ctx.repo, settings: ctx.settings.clone(), repo_public: ctx.repo_public }
    }

    fn master() -> RefName {
        RefName::new(DEFAULT_REF).expect("valid ref name")
    }

    /// `Wiki#default_oid`.
    pub async fn head(&self, ctx: &WikiContext) -> Result<Option<Oid>, WikiError> {
        Ok(self.refs.current(ctx.repo.wiki, &Self::master()).await?)
    }

    /// Whether `p` may edit (`wiki_writable_by?`).
    pub fn writable(&self, ctx: &WikiContext, p: &Principal) -> bool {
        self.wiki_authz(ctx).writable(p)
    }

    /// `read_wiki_pages(oid)`: renderable pages, sidebars and footers.
    pub async fn pages_at(&self, ctx: &WikiContext, oid: &Oid) -> Result<PageSet, WikiError> {
        let files = self.reader.files(ctx.repo.wiki, oid, MAX_WIKI_FILES).await?;
        let mut set = PageSet::default();
        for f in files {
            let filename = page::basename(&f.path);
            if !page::valid_page_name(filename) {
                continue;
            }
            let p = WikiPage { path: f.path.clone(), oid: f.oid.as_str().to_owned(), revision: Some(oid.as_str().to_owned()) };
            let dir = p.dirname().to_owned();
            if page::is_sidebar(filename) {
                set.sidebars.retain(|(d, _)| *d != dir);
                set.sidebars.push((dir, p));
            } else if page::is_footer(filename) {
                set.footers.retain(|(d, _)| *d != dir);
                set.footers.push((dir, p));
            } else {
                set.pages.push(p);
            }
        }
        Ok(set)
    }

    /// All pages at the head; empty for a wiki without commits.
    pub async fn pages(&self, ctx: &WikiContext) -> Result<PageSet, WikiError> {
        match self.head(ctx).await? {
            Some(oid) => self.pages_at(ctx, &oid).await,
            None => Ok(PageSet::default()),
        }
    }

    /// `PagesCollection#find`: the first page whose name matches.
    pub async fn find(&self, ctx: &WikiContext, name: &str) -> Result<Option<WikiPage>, WikiError> {
        if name.is_empty() {
            return Ok(None);
        }
        let Some(oid) = self.head(ctx).await? else { return Ok(None) };
        self.find_at(ctx, name, &oid).await
    }

    async fn find_at(&self, ctx: &WikiContext, name: &str, oid: &Oid) -> Result<Option<WikiPage>, WikiError> {
        let set = self.pages_at(ctx, oid).await?;
        Ok(set.entries().into_iter().find(|p| page::name_match(name, &p.path)).cloned())
    }

    /// A page's content.
    pub async fn read(&self, ctx: &WikiContext, p: &WikiPage) -> Result<Vec<u8>, WikiError> {
        let oid = Oid::new(&p.oid).ok_or(WikiError::NotFound)?;
        self.reader.read(ctx.repo.wiki, &oid).await?.ok_or(WikiError::NotFound)
    }

    /// `Page#versions`: commits touching the page, newest first.
    pub async fn history(&self, ctx: &WikiContext, p: &WikiPage, skip: usize, max: usize) -> Result<Vec<WikiCommit>, WikiError> {
        let Some(head) = self.head(ctx).await? else { return Ok(Vec::new()) };
        Ok(self.reader.history(ctx.repo.wiki, &head, &p.path, skip, max).await?)
    }

    /// The checks every writer runs first: archived repositories are 404,
    /// then `wiki_writable_by?`, `prevent_unwanted_edit!`, the primary email.
    fn precheck(&self, ctx: &WikiContext, p: &Principal, actor: &ContentActor, op: WikiOperation) -> Result<(), WikiError> {
        if ctx.archived {
            return Err(WikiError::NotFound);
        }
        if !self.writable(ctx, p) {
            return Err(WikiError::Forbidden);
        }
        policy::prevent_unwanted_edit(actor, ctx.repo_owner_id, op, ctx.spam_checks).map_err(WikiError::UnwantedEdit)?;
        policy::check_primary_email(actor).map_err(|_| WikiError::NoPrimaryEmail)
    }

    /// Writes the change set on top of `parent` and moves `master` from
    /// `parent` to the new commit through the write path.
    async fn commit(
        &self,
        ctx: &WikiContext,
        p: &Principal,
        parent: Option<&Oid>,
        message: &str,
        committer: &CommitIdentity,
        changes: &[TreeChange],
    ) -> Result<Oid, WikiError> {
        let new = self.writer.create_tree_changes(ctx.repo.wiki, parent, message, committer, changes).await?;
        let expected = parent.cloned().unwrap_or_else(|| Oid::new(ZERO).expect("zero oid"));
        let cmd = UpdateRef::new(ctx.repo.wiki, Self::master(), expected, new.clone())
            .map_err(|_| WikiError::Write(ServiceError::Domain(gitvault_core::error::DomainError::NoOp)))?;
        let authz = self.wiki_authz(ctx);
        let svc = UpdateRefService {
            refs: self.refs,
            tx: self.tx,
            reconcile: self.reconcile,
            authz: &authz,
            protections: self.protections,
            hooks: self.hooks,
            rulesets: self.rulesets,
            status_checks: &FailClosedStatusChecks,
        };
        match svc.update_ref(p, cmd).await {
            Ok(_) => {}
            Err(ServiceError::Unauthorized) => return Err(WikiError::Forbidden),
            Err(e) => return Err(WikiError::Write(e)),
        }
        // fire_changed_callbacks -> bump_wiki_caches
        self.store.bump(ctx.repo.parent, ctx.now).await?;
        Ok(new)
    }

    /// `PagesCollection#create`. `name` is the title as typed.
    #[allow(clippy::too_many_arguments)]
    pub async fn create(
        &self,
        ctx: &WikiContext,
        p: &Principal,
        actor: &ContentActor,
        committer: &CommitIdentity,
        name: &str,
        format: PageFormat,
        data: &str,
        message: Option<&str>,
    ) -> Result<WikiPage, WikiError> {
        if name.chars().count() > MAX_TITLE_LENGTH {
            return Err(WikiError::TitleTooLong);
        }
        let head = self.head(ctx).await?;
        if let Some(h) = &head {
            if self.find_at(ctx, name, h).await?.is_some() {
                return Err(WikiError::Duplicate);
            }
        }
        self.precheck(ctx, p, actor, WikiOperation::Create)?;
        let ext = format.extension().ok_or(WikiError::InvalidFormat)?;
        let message = match message.filter(|m| !m.trim().is_empty()) {
            Some(m) => m.to_owned(),
            None => format!("Created {name} ({})", format.as_str()),
        };
        let data = page::normalize_newlines(data, None);
        let saved = page::treat_special_characters_for_saving(name);
        let filename = format!("{saved}.{ext}");
        let changes = vec![(filename, Some(data.into_bytes()))];
        let oid = self.commit(ctx, p, head.as_ref(), &message, committer, &changes).await?;
        self.find_at(ctx, &saved, &oid).await?.ok_or(WikiError::NotFound)
    }

    /// `Page#update`: new content, and optionally a new name or format
    /// (a rename deletes the old path). As in legacy, a missing `new_name`
    /// falls back to the stored name, whose `-` then become U+2010, so
    /// callers pass the title (the controller sends the form's title).
    #[allow(clippy::too_many_arguments)]
    pub async fn update(
        &self,
        ctx: &WikiContext,
        p: &Principal,
        actor: &ContentActor,
        committer: &CommitIdentity,
        current: &WikiPage,
        new_name: Option<&str>,
        data: &str,
        new_format: Option<PageFormat>,
        message: Option<&str>,
    ) -> Result<WikiPage, WikiError> {
        self.precheck(ctx, p, actor, WikiOperation::Edit)?;
        let format = current.format().ok_or(WikiError::InvalidFormat)?;
        let new_name = new_name.filter(|n| !n.trim().is_empty()).unwrap_or(current.name());
        let new_name = page::treat_special_characters_for_saving(new_name);
        let new_format = new_format.unwrap_or(format);
        let ext = new_format.extension().ok_or(WikiError::InvalidFormat)?;
        let new_filename = format!("{new_name}.{ext}");

        let head = self.head(ctx).await?;
        // check_for_renamed_duplicate
        if current.is_rename(&new_filename) {
            let target = page::cname(page::bare_name(&new_filename), "-");
            if let Some(h) = &head {
                if let Some(other) = self.find_at(ctx, &target, h).await? {
                    if other.name() != current.name() {
                        return Err(WikiError::RenameTargetExists);
                    }
                }
            }
        }
        let message = match message.filter(|m| !m.trim().is_empty()) {
            Some(m) => m.to_owned(),
            None => {
                let fmt = if format != new_format {
                    format!("{} => {}", format.as_str(), new_format.as_str())
                } else {
                    format.as_str().to_owned()
                };
                format!("Updated {} ({fmt})", current.title())
            }
        };
        let old = String::from_utf8_lossy(&self.read(ctx, current).await?).into_owned();
        let data = page::normalize_newlines(data, Some(&old)).into_bytes();
        let changes = if current.is_rename(&new_filename) {
            vec![(current.path.clone(), None), (new_filename, Some(data))]
        } else {
            vec![(current.path.clone(), Some(data))]
        };
        let oid = self.commit(ctx, p, head.as_ref(), &message, committer, &changes).await?;
        self.find_at(ctx, &new_name, &oid).await?.ok_or(WikiError::NotFound)
    }

    /// `Page#remove`. Returns the new head.
    pub async fn remove(
        &self,
        ctx: &WikiContext,
        p: &Principal,
        actor: &ContentActor,
        committer: &CommitIdentity,
        current: &WikiPage,
        message: Option<&str>,
    ) -> Result<Oid, WikiError> {
        self.precheck(ctx, p, actor, WikiOperation::Delete)?;
        let message = match message.filter(|m| !m.trim().is_empty()) {
            Some(m) => m.to_owned(),
            None => format!("Destroyed {} ({})", current.title(), current.format().map_or("", PageFormat::as_str)),
        };
        let head = self.head(ctx).await?;
        self.commit(ctx, p, head.as_ref(), &message, committer, &[(current.path.clone(), None)]).await
    }
}

/// The controller's first page: `Home`, committed as "Initial Home page".
pub const DEFAULT_HOME_TITLE: &str = "Home";
pub const DEFAULT_HOME_MESSAGE: &str = "Initial Home page";

/// `initialize_wiki(user)`: the row, then the repository on disk; a failed
/// init removes the row again. Users who cannot edit wikis are a no-op.
pub async fn initialize_wiki<St: WikiStore, X: WikiObjectWriter>(
    store: &St,
    writer: &X,
    parent: gitvault_core::ids::RepoId,
    can_edit_wikis: bool,
) -> Result<Option<RepositoryWiki>, WikiError> {
    if !can_edit_wikis {
        return Ok(None);
    }
    let (row, created) = match store.find(parent).await? {
        Some(r) => (r, false),
        None => (store.create(parent).await?, true),
    };
    if let Err(e) = writer.init(row.repo.wiki).await {
        if created {
            store.destroy(parent).await?;
        }
        return Err(e.into());
    }
    Ok(Some(row))
}
