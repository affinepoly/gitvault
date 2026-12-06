//! [`WikiReader`] over `gitvault_git`'s [`ObjectReader`]. The wiki is
//! addressed by its own `RepoId`; the locator maps it to `<nwo>.wiki.git`.

use std::future::Future;

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::objects::{Lookup, LogQuery, ObjectReader};

use crate::ports::{WikiCommit, WikiFile, WikiReader};

/// Largest page read (legacy reads whole blobs; this bounds memory).
pub const MAX_PAGE_BYTES: u64 = 10 * 1024 * 1024;

pub struct GitWikiReader<O>(pub O);

#[allow(clippy::manual_async_fn)] // explicit `Send` futures, as the port requires
impl<O: ObjectReader> WikiReader for GitWikiReader<O> {
    fn files<'a>(
        &'a self,
        wiki: RepoId,
        commit: &'a Oid,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<WikiFile>, GitError>> + Send + 'a {
        async move {
            let listing = match self.0.list_tree(wiki, commit, true).await? {
                Lookup::Found(l) => l,
                _ => return Ok(Vec::new()),
            };
            Ok(listing
                .entries
                .into_iter()
                .take(limit)
                .filter(|e| e.object_type == ObjectType::Blob)
                .map(|e| WikiFile { path: e.path, oid: e.oid })
                .collect())
        }
    }

    fn read<'a>(&'a self, wiki: RepoId, blob: &'a Oid) -> impl Future<Output = Result<Option<Vec<u8>>, GitError>> + Send + 'a {
        async move { Ok(self.0.read_blob(wiki, blob, MAX_PAGE_BYTES).await?.found().map(|b| b.data)) }
    }

    fn history<'a>(
        &'a self,
        wiki: RepoId,
        start: &'a Oid,
        path: &'a str,
        skip: usize,
        max: usize,
    ) -> impl Future<Output = Result<Vec<WikiCommit>, GitError>> + Send + 'a {
        async move {
            let q = LogQuery { path: Some(path.to_owned()), skip, max_count: max, ..Default::default() };
            let oids = self.0.log(wiki, start, &q).await?;
            let commits = self.0.read_commits(wiki, &oids).await?;
            Ok(commits
                .into_iter()
                .map(|c| WikiCommit {
                    oid: c.oid,
                    message: c.message.trim_end_matches('\n').to_owned(),
                    author_name: c.author.name,
                    author_email: c.author.email,
                    time: c.author.time,
                })
                .collect())
        }
    }
}
