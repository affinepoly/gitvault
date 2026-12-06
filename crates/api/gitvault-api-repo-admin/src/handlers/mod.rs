//! Route handlers, one module per legacy file.

pub mod autolinks;
pub mod forks;
pub mod invitations;
pub mod keys;
pub mod stars;
pub mod topics;
pub mod transfer;

use std::future::Future;

use axum::response::Response;

use gitvault_api::Backend;

use crate::error::Fail;
use crate::RepoAdminBackend;

pub(crate) type R<T = Response> = Result<T, Fail>;

/// Runs a handler body; errors render with the operation's documentation path.
pub(crate) async fn run<B: RepoAdminBackend>(b: &B, doc: &str, f: impl Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config(), doc),
    }
}

/// Operation documentation paths (`@documentation_url`, open_api.rb:44).
pub(crate) mod doc {
    pub const LIST_KEYS: &str = "/rest/deploy-keys/deploy-keys#list-deploy-keys";
    pub const GET_KEY: &str = "/rest/deploy-keys/deploy-keys#get-a-deploy-key";
    pub const CREATE_KEY: &str = "/rest/deploy-keys/deploy-keys#create-a-deploy-key";
    pub const DELETE_KEY: &str = "/rest/deploy-keys/deploy-keys#delete-a-deploy-key";
    pub const LIST_AUTOLINKS: &str = "/rest/repos/autolinks#get-all-autolinks-of-a-repository";
    pub const GET_AUTOLINK: &str = "/rest/repos/autolinks#get-an-autolink-reference-of-a-repository";
    pub const CREATE_AUTOLINK: &str = "/rest/repos/autolinks#create-an-autolink-reference-for-a-repository";
    pub const DELETE_AUTOLINK: &str = "/rest/repos/autolinks#delete-an-autolink-reference-from-a-repository";
    pub const GET_TOPICS: &str = "/rest/repos/repos#get-all-repository-topics";
    pub const REPLACE_TOPICS: &str = "/rest/repos/repos#replace-all-repository-topics";
    pub const TRANSFER: &str = "/rest/repos/repos#transfer-a-repository";
    pub const LIST_INVITATIONS: &str = "/rest/collaborators/invitations#list-repository-invitations";
    pub const UPDATE_INVITATION: &str = "/rest/collaborators/invitations#update-a-repository-invitation";
    pub const DELETE_INVITATION: &str = "/rest/collaborators/invitations#delete-a-repository-invitation";
    pub const LIST_MY_INVITATIONS: &str =
        "/rest/collaborators/invitations#list-repository-invitations-for-the-authenticated-user";
    pub const ACCEPT_INVITATION: &str = "/rest/collaborators/invitations#accept-a-repository-invitation";
    pub const DECLINE_INVITATION: &str = "/rest/collaborators/invitations#decline-a-repository-invitation";
    pub const ADD_COLLABORATOR: &str = "/rest/collaborators/collaborators#add-a-repository-collaborator";
    /// The explicit `documentation_url` add-collaborator errors pass.
    pub const ADD_COLLABORATOR_REF: &str = "/rest/reference/repos#add-a-repository-collaborator";
    pub const LIST_FORKS: &str = "/rest/repos/forks#list-forks";
    pub const CREATE_FORK: &str = "/rest/repos/forks#create-a-fork";
    pub const STARGAZERS: &str = "/rest/activity/starring#list-stargazers";
    pub const STAR: &str = "/rest/activity/starring#star-a-repository-for-the-authenticated-user";
    pub const UNSTAR: &str = "/rest/activity/starring#unstar-a-repository-for-the-authenticated-user";
    pub const CHECK_STAR: &str = "/rest/activity/starring#check-if-a-repository-is-starred-by-the-authenticated-user";
    pub const MY_STARRED: &str = "/rest/activity/starring#list-repositories-starred-by-the-authenticated-user";
    pub const USER_STARRED: &str = "/rest/activity/starring#list-repositories-starred-by-a-user";
}
