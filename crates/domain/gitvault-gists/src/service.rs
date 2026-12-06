//! Gist operations behind the REST endpoints (`app/api/gists.rb`,
//! `app/api/gist_comments.rb`) and the model methods they call.

use gitvault_core::auth::Principal;
use gitvault_core::refs::Oid;

use crate::authz;
use crate::error::GistError;
use crate::files::apply_read_budget;
use crate::model::{Gist, GistComment, GistFile, GistUser, HistoryEntry, ListFilter, NewGist, Page, DEFAULT_BRANCH};
use crate::ports::{Author, Clock, GistCredentials, GistGit, GistRefs, GistStore, GistUsers, Stage};
use crate::validation::{self, blank, Content, FieldError, FileInput, FileParam};

/// `MYSQL_UNICODE_BLOB_LIMIT` (`lib/github/config/mysql.rb:253`), the
/// comment body bytesize limit (`gist_comment.rb:33`).
pub const COMMENT_BODY_MAX_BYTES: usize = 262_144;

/// Sample of history in a full gist body (`gist_history`, `max_revisions = 30`).
pub const HISTORY_SAMPLE: usize = 30;

pub struct GistService<St, G, R, U, C, K> {
    pub store: St,
    pub git: G,
    pub refs: R,
    pub users: U,
    pub creds: C,
    pub clock: K,
}

/// A gist update (`PATCH /gists/:gist_id`).
#[derive(Clone, Debug, Default)]
pub struct UpdateGist {
    /// `Some` when the body has a `description` key (`null` clears it).
    pub description: Option<Option<String>>,
    pub files: Vec<FileParam>,
}

/// `commit_contents!` (`gist.rb:1189-1253`): turns `contents` into staged
/// changes against the current files. `preserve_line_endings` is always set
/// by the API, so content is committed as sent.
pub fn stages_for(contents: &[FileInput], existing: &[GistFile]) -> Vec<Stage> {
    let mut generated = existing.iter().filter(|f| f.name.contains("gistfile")).count();
    let mut stages = Vec::new();
    for file in contents {
        let mut filename = file.name.trim_matches(|c: char| c.is_whitespace() || c == '\0').to_string();
        if blank(&filename) {
            generated += 1;
            filename = format!("gistfile{generated}.txt");
        }
        let original = existing
            .iter()
            .find(|f| f.name == filename)
            .or_else(|| file.oid.as_ref().and_then(|oid| existing.iter().find(|f| &f.oid == oid)));
        let data = match &file.value {
            Some(Content::Text(s)) => Some(s.clone().into_bytes()),
            _ => None,
        };
        if original.is_some() && !file.delete && data.is_none() {
            // Content not sent for an existing file: leave it as is.
            continue;
        }
        match original {
            Some(_) if file.delete => stages.push(Stage::Remove { name: filename }),
            Some(o) if o.name != filename => {
                stages.push(Stage::Move { from: o.name.clone(), to: filename, data: data.unwrap_or_default() })
            }
            _ => stages.push(Stage::Add { name: filename, data: data.unwrap_or_default() }),
        }
    }
    stages
}

impl<St, G, R, U, C, K> GistService<St, G, R, U, C, K>
where
    St: GistStore,
    G: GistGit,
    R: GistRefs,
    U: GistUsers,
    C: GistCredentials,
    K: Clock,
{
    // ----- lookups -----

    /// `find_gist!` + `control_access :get_gist`: any active gist, for anyone.
    pub async fn find(&self, principal: &Principal, repo_name: &str) -> Result<Gist, GistError> {
        authz::viewer(principal)?;
        self.store.by_repo_name(repo_name).await?.ok_or(GistError::NotFound)
    }

    pub async fn user(&self, id: u64) -> Option<GistUser> {
        self.users.user(id).await
    }

    pub async fn parent(&self, gist: &Gist) -> Result<Option<Gist>, GistError> {
        match gist.parent_id {
            Some(p) => Ok(self.store.by_id(p).await?),
            None => Ok(None),
        }
    }

    pub async fn head(&self, gist: &Gist) -> Result<Option<Oid>, GistError> {
        Ok(self.refs.head(gist.repo_id, &gist.default_branch).await?)
    }

    /// `ref_to_sha`: the default branch name, or a commit oid (prefix).
    pub async fn resolve(&self, gist: &Gist, rev: &str) -> Result<Option<Oid>, GistError> {
        if rev == gist.default_branch {
            return self.head(gist).await;
        }
        Ok(self.git.resolve(gist.repo_id, rev).await?)
    }

    /// `Gist#files(oid)`: files at a commit, read with the shared budget.
    pub async fn files_at(&self, gist: &Gist, commit: Option<&Oid>) -> Result<Vec<GistFile>, GistError> {
        match commit {
            None => Ok(Vec::new()),
            Some(c) => Ok(apply_read_budget(self.git.files(gist.repo_id, c).await?)),
        }
    }

    /// History from `from` (default: the branch head).
    pub async fn history(
        &self,
        gist: &Gist,
        from: Option<&Oid>,
        skip: usize,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>, GistError> {
        let head;
        let from = match from {
            Some(f) => f,
            None => match self.head(gist).await? {
                Some(h) => {
                    head = h;
                    &head
                }
                None => return Ok(Vec::new()),
            },
        };
        Ok(self.git.history(gist.repo_id, from, skip, limit).await?)
    }

    /// The user a history entry is attributed to.
    pub async fn author_user(&self, entry: &HistoryEntry) -> Option<GistUser> {
        self.users.by_email(&entry.author_email).await
    }

    /// `comment_count` batch method (`gist.rb:436`): 0 when comments are off.
    pub async fn comment_count(&self, gist: &Gist) -> Result<u64, GistError> {
        if !gist.comments_enabled {
            return Ok(0);
        }
        Ok(self.store.comment_count(gist.id).await?)
    }

    /// `Gist#visible_forks` (`gist.rb:385`): only public forks of a public gist.
    pub async fn forks(&self, principal: &Principal, gist: &Gist, page: Page) -> Result<(Vec<Gist>, u64), GistError> {
        authz::viewer(principal)?;
        let filter = ListFilter { fork_of: Some(gist.id), public_only: gist.public, ..Default::default() };
        Ok(self.store.list(filter, page).await?)
    }

    // ----- listings -----

    /// `all_or_public_gists_for_user`: secret gists only for their owner.
    fn owner_filter(&self, principal: &Principal, user: u64, base: ListFilter) -> ListFilter {
        let public_only = !authz::may_list_secret(principal, &self.creds, user);
        ListFilter { public_only, ..base }
    }

    /// `GET /users/:user/gists`.
    pub async fn list_for_user(
        &self,
        principal: &Principal,
        user: u64,
        since: Option<i64>,
        page: Page,
    ) -> Result<(Vec<Gist>, u64), GistError> {
        authz::viewer(principal)?;
        let f = self.owner_filter(principal, user, ListFilter { owner: Some(user), since, ..Default::default() });
        Ok(self.store.list(f, page).await?)
    }

    /// `GET /gists/public` and anonymous `GET /gists`.
    pub async fn list_public(&self, principal: &Principal, since: Option<i64>, page: Page) -> Result<(Vec<Gist>, u64), GistError> {
        authz::viewer(principal)?;
        let f = ListFilter { public_only: true, since, ..Default::default() };
        Ok(self.store.list(f, page).await?)
    }

    /// `GET /gists/starred`.
    pub async fn list_starred(&self, principal: &Principal, since: Option<i64>, page: Page) -> Result<(Vec<Gist>, u64), GistError> {
        let user = authz::require_user(principal)?;
        let f = self.owner_filter(principal, user, ListFilter { starred_by: Some(user), since, ..Default::default() });
        Ok(self.store.list(f, page).await?)
    }

    // ----- writes -----

    fn author(&self, user: &GistUser) -> Author {
        Author { name: user.login.clone(), email: user.email.clone(), time: self.clock.now() }
    }

    async fn require_gist_user(&self, id: u64) -> Result<GistUser, GistError> {
        self.users.user(id).await.ok_or(GistError::AuthenticationRequired)
    }

    /// `POST /gists` (`Gist::Creator#create`, `creator.rb`).
    pub async fn create(
        &self,
        principal: &Principal,
        public: bool,
        description: Option<String>,
        files: &[FileParam],
    ) -> Result<Gist, GistError> {
        let user_id = authz::writer(principal, &self.creds)?;
        let user = self.require_gist_user(user_id).await?;
        let contents = validation::data_to_contents(files, None);
        let ctx = validation::Context {
            creating: true,
            is_fork: false,
            changed_description: description.as_deref(),
            verified_email: user.verified_email,
            existing_names: &[],
        };
        let errors = validation::validate(&ctx, contents.as_deref());
        if !errors.is_empty() {
            return Err(GistError::Invalid(errors));
        }
        let now = self.clock.now();
        let gist = self
            .store
            .insert(NewGist {
                owner_id: Some(user_id),
                public,
                description,
                parent_id: None,
                default_branch: user.default_branch.clone().unwrap_or_else(|| DEFAULT_BRANCH.to_string()),
                now,
            })
            .await?;
        let stages = stages_for(contents.as_deref().unwrap_or_default(), &[]);
        let result = async {
            self.git.init(gist.repo_id).await?;
            let oid = self.git.commit(gist.repo_id, None, &stages, &self.author(&user)).await?;
            self.refs.advance(principal, gist.repo_id, &gist.default_branch, None, &oid).await?;
            Ok::<_, GistError>(())
        }
        .await;
        if let Err(e) = result {
            // `gist.destroy` when the repository cannot be created.
            self.store.remove(gist.id).await?;
            return Err(e);
        }
        Ok(gist)
    }

    /// `PATCH /gists/:gist_id` (`Gist#update` with `contents`).
    pub async fn update(&self, principal: &Principal, repo_name: &str, req: UpdateGist) -> Result<Gist, GistError> {
        let mut gist = self.find(principal, repo_name).await?;
        let user_id = authz::editor(principal, &self.creds, &gist)?;
        let head = self.head(&gist).await?;
        let existing = self.files_at(&gist, head.as_ref()).await?;
        let contents = validation::data_to_contents(&req.files, Some(&existing));
        let names: Vec<String> = existing.iter().map(|f| f.name.clone()).collect();
        let changed = req.description.as_ref().filter(|d| **d != gist.description);
        let ctx = validation::Context {
            creating: false,
            is_fork: gist.is_fork(),
            changed_description: changed.and_then(|d| d.as_deref()),
            verified_email: true,
            existing_names: &names,
        };
        let errors = validation::validate(&ctx, contents.as_deref());
        if !errors.is_empty() {
            return Err(GistError::Invalid(errors));
        }
        if let Some(contents) = contents {
            let user = self.require_gist_user(user_id).await?;
            let stages = stages_for(&contents, &existing);
            let oid = self.git.commit(gist.repo_id, head.as_ref(), &stages, &self.author(&user)).await?;
            self.refs.advance(principal, gist.repo_id, &gist.default_branch, head.as_ref(), &oid).await?;
        }
        if let Some(d) = req.description {
            gist.description = d;
        }
        gist.updated_at = self.clock.now();
        self.store.update(&gist).await?;
        Ok(gist)
    }

    /// `DELETE /gists/:gist_id` (`Gist#remove`).
    pub async fn delete(&self, principal: &Principal, repo_name: &str) -> Result<(), GistError> {
        let gist = self.find(principal, repo_name).await?;
        authz::editor(principal, &self.creds, &gist)?;
        Ok(self.store.remove(gist.id).await?)
    }

    /// `POST /gists/:gist_id/forks` (`Gist#fork`, `gist.rb:394`). Returns
    /// an existing fork by the same user.
    pub async fn fork(&self, principal: &Principal, repo_name: &str) -> Result<Gist, GistError> {
        let mut parent = self.find(principal, repo_name).await?;
        let user_id = authz::writer(principal, &self.creds)?;
        if parent.owner_id == Some(user_id) {
            return Err(GistError::OwnFork);
        }
        if let Some(existing) = self.store.fork_by(parent.id, user_id).await? {
            return Ok(existing);
        }
        let user = self.require_gist_user(user_id).await?;
        let ctx = validation::Context {
            creating: true,
            is_fork: true,
            changed_description: None,
            verified_email: user.verified_email,
            existing_names: &[],
        };
        let errors = validation::validate(&ctx, None);
        if !errors.is_empty() {
            return Err(GistError::Invalid(errors));
        }
        let head = self.head(&parent).await?;
        let now = self.clock.now();
        // copy_properties_from_parent (`creator.rb`); the branch is the
        // parent's default branch (`gist_repo_branch`).
        let fork = self
            .store
            .insert(NewGist {
                owner_id: Some(user_id),
                public: parent.public,
                description: parent.description.clone(),
                parent_id: Some(parent.id),
                default_branch: parent.default_branch.clone(),
                now,
            })
            .await?;
        let result = async {
            self.git.init(fork.repo_id).await?;
            if let Some(h) = &head {
                self.git.import(fork.repo_id, parent.repo_id, h).await?;
                self.refs.advance(principal, fork.repo_id, &fork.default_branch, None, h).await?;
            }
            Ok::<_, GistError>(())
        }
        .await;
        if let Err(e) = result {
            self.store.remove(fork.id).await?;
            return Err(e);
        }
        // self.touch
        parent.updated_at = now;
        self.store.update(&parent).await?;
        Ok(fork)
    }

    // ----- stars -----

    /// `GET /gists/:gist_id/star` (`:gist_star_reader`).
    pub async fn is_starred(&self, principal: &Principal, repo_name: &str) -> Result<bool, GistError> {
        let gist = self.find(principal, repo_name).await?;
        let user = authz::require_user(principal)?;
        Ok(self.store.is_starred(gist.id, user).await?)
    }

    /// `PUT` / `DELETE /gists/:gist_id/star` (`:gist_starrer`).
    pub async fn set_star(&self, principal: &Principal, repo_name: &str, starred: bool) -> Result<(), GistError> {
        let gist = self.find(principal, repo_name).await?;
        let user = authz::writer(principal, &self.creds)?;
        if starred {
            self.store.star(gist.id, user, self.clock.now()).await?;
        } else {
            self.store.unstar(gist.id, user).await?;
        }
        Ok(())
    }

    // ----- comments -----

    /// `GET /gists/:gist_id/comments`: empty when comments are disabled.
    pub async fn comments(&self, principal: &Principal, gist: &Gist, page: Page) -> Result<(Vec<GistComment>, u64), GistError> {
        authz::viewer(principal)?;
        if !gist.comments_enabled {
            return Ok((Vec::new(), 0));
        }
        Ok(self.store.comments(gist.id, page).await?)
    }

    /// `GET /gists/:gist_id/comments/:id` (`:get_gist_comment`: everyone).
    pub async fn comment(&self, principal: &Principal, gist: &Gist, id: u64) -> Result<GistComment, GistError> {
        authz::viewer(principal)?;
        self.store.comment(gist.id, id).await?.ok_or(GistError::NotFound)
    }

    /// `GistComment` validations (`gist_comment.rb:32-35`).
    async fn validate_comment(&self, gist: &Gist, user: u64, body: Option<&str>) -> Vec<FieldError> {
        let mut errors = Vec::new();
        let body_s = body.unwrap_or("");
        if blank(body_s) {
            errors.push(FieldError::new("body", "can't be blank"));
        }
        if body_s.len() > COMMENT_BODY_MAX_BYTES {
            errors.push(FieldError::new(
                "body",
                &format!("is too long (maximum is {} characters)", COMMENT_BODY_MAX_BYTES / 4),
            ));
        }
        // ensure_not_blocked_by_author (`gist_comment.rb:309`)
        if let Some(owner) = gist.owner_id {
            if owner != user && self.users.blocked_by(user, owner).await {
                errors.push(FieldError::new("user", "is blocked"));
            }
        }
        // comments_enabled (`gist_comment.rb:313`)
        if !gist.comments_enabled {
            errors.push(FieldError::new("gist", "comments are disabled"));
        }
        errors
    }

    /// `POST /gists/:gist_id/comments`.
    pub async fn create_comment(&self, principal: &Principal, gist: &Gist, body: Option<String>) -> Result<GistComment, GistError> {
        let user = authz::writer(principal, &self.creds)?;
        // ensure_not_blocked! (`users_dependency.rb:14`)
        if let Some(owner) = gist.owner_id {
            if owner != user && self.users.blocked_by(user, owner).await {
                return Err(GistError::Blocked);
            }
        }
        let errors = self.validate_comment(gist, user, body.as_deref()).await;
        if !errors.is_empty() {
            return Err(GistError::Invalid(errors));
        }
        Ok(self.store.add_comment(gist.id, user, body.unwrap_or_default(), self.clock.now()).await?)
    }

    /// `PATCH /gists/:gist_id/comments/:id` (`update_body`).
    pub async fn update_comment(
        &self,
        principal: &Principal,
        gist: &Gist,
        id: u64,
        body: Option<String>,
    ) -> Result<GistComment, GistError> {
        authz::viewer(principal)?;
        let mut comment = self.store.comment(gist.id, id).await?.ok_or(GistError::NotFound)?;
        let user = authz::comment_editor(principal, &self.creds, &comment)?;
        let errors = self.validate_comment(gist, user, body.as_deref()).await;
        if !errors.is_empty() {
            return Err(GistError::Invalid(errors));
        }
        comment.body = body.unwrap_or_default();
        comment.updated_at = self.clock.now();
        self.store.update_comment(&comment).await?;
        Ok(comment)
    }

    /// `DELETE /gists/:gist_id/comments/:id`.
    pub async fn delete_comment(&self, principal: &Principal, gist: &Gist, id: u64) -> Result<(), GistError> {
        authz::viewer(principal)?;
        let comment = self.store.comment(gist.id, id).await?.ok_or(GistError::NotFound)?;
        authz::comment_editor(principal, &self.creds, &comment)?;
        Ok(self.store.delete_comment(gist.id, id).await?)
    }
}

#[cfg(test)]
mod tests;
