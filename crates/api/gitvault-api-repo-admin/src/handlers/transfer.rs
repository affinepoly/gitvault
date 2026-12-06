//! Repository transfer (app/api/repositories.rb:835 and
//! app/platform/mutations/transfer_repository.rb).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_core::auth::{Action, CredentialKind, Principal};
use gitvault_core::RepoId;
use gitvault_repo_admin::transfer::{self, error_sentence, TransferError, TransferRequest};
use gitvault_repos::service::find_active;
use gitvault_repos::{AccountLookup, RepoStore};

use super::{doc, run};
use crate::access::{can, control, denied, int_id, store, viewer, who, Deny};
use crate::error::Fail;
use crate::input::{LinkSchema, Ty};
use crate::json::{raw, Obj, J};
use crate::serial::status_json;
use crate::{AdminLookups, AdminPolicy, RepoAdminBackend};

/// `repository-transfer` link `transfer-legacy`.
const TRANSFER: LinkSchema = LinkSchema {
    fragment: "links/0/schema",
    types: &[Ty::Object],
    properties: &[("new_owner", Ty::Str, None), ("team_ids", Ty::Arr, Some(Ty::Int))],
    required: &["new_owner"],
    any_of_required: &[],
    closed: false,
};

/// POST /repositories/{id}/transfer (repositories.rb:835). Answers 202 with
/// `graphql_simple_repository_hash`; the move happens behind
/// [`gitvault_repo_admin::transfer::TransferExecutor`].
pub async fn transfer<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::TRANSFER, async {
        let p = who(&*b, &authed, &headers)?;
        let data = TRANSFER.receive(&body)?;
        let login = data.get("new_owner").and_then(Value::as_str).unwrap_or_default();
        let target = b.accounts().by_login(login).ok_or_else(|| Fail::new(422, "Invalid new_owner"))?;
        // `find_repo` (no bang): a missing repository fails `control_access`.
        let repo = match int_id(&id).and_then(RepoId::new) {
            Some(rid) => find_active(b.repos(), rid).await.map_err(store)?,
            None => None,
        };
        // `allow_integrations: false`, `challenge: true`, `forbid: repository&.public?`.
        let Some(repo) = repo else {
            return Err(if matches!(p, Principal::Anonymous) { Fail::status(401) } else { Fail::not_found() });
        };
        if let Principal::Installation { .. } = p {
            return Err(Fail::new(403, CredentialKind::App.forbidden_message()));
        }
        let how = Deny { forbid: repo.visibility.is_public(), challenge: true };
        // `repo_transferer` (roles.rb:807-830): `oauth_allows_access?` and
        // `administration` writable (`Action::EditRepo`). Granular actors
        // never pass here: a fine-grained token cannot hold both owners,
        // and an app's installation on the new owner is not visible
        // through the credential port.
        control(&*b, &p, Action::EditRepo, &repo, how)?;
        if p.grant().is_some_and(|g| matches!(g.kind(), CredentialKind::FineGrainedToken | CredentialKind::App)) {
            return Err(denied(&*b, &p, Action::EditRepo, &repo, how));
        }
        // The destination organization's OAuth app policy is not modelled:
        // OAuth app tokens are refused for organization targets.
        if target.is_org() && p.grant().is_some_and(|g| g.kind() == CredentialKind::OauthApp) {
            return Err(Fail::new(403, format!("The OAuth application is not authorized for access to {}.", target.login)));
        }
        let requester_id = viewer(&p).ok_or_else(Fail::not_found)?;
        let requester = b.accounts().by_id(requester_id).ok_or_else(Fail::not_found)?;
        let new_name = data.get("new_name").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
        let team_ids: Vec<u64> =
            data.get("team_ids").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
        let wanted_name = new_name.unwrap_or(&repo.name).to_owned();
        let target_name_readable = match b.repos().find_by_name(target.id, &wanted_name).await.map_err(store)? {
            Some(existing) => can(&*b, &p, Action::ReadRefs, &existing),
            None => false,
        };
        let mut facts = b.policy().transfer_facts(&repo, &requester, &target);
        facts.requester_can_admin = true;
        facts.target_name_readable = target_name_readable;
        let req = TransferRequest { repo: &repo, requester: &requester, target: &target, new_name, team_ids };
        match transfer::transfer(b.repos(), b.transfers(), req, &facts).await {
            Ok(_) => Ok(status_json(202, &raw(b.lookups().simple_repository(&repo)))),
            // `deprecated_deliver_graphql_error` for `Errors::Unprocessable`.
            Err(TransferError::Invalid(errs)) => Err(Fail::status(422).with_errors(J::A(vec![J::O(
                Obj::new()
                    .put("resource", "Repository")
                    .put("code", "unprocessable")
                    .put("field", "data")
                    .put("message", error_sentence(&errs)),
            )]))),
            // A request the target accepts (a user other than the
            // requester, `requires_transfer_requests_from?`) cannot be
            // delivered: refused, nothing moves.
            Err(TransferError::RequestUnsupported) => Err(Fail::status(422).with_errors(J::A(vec![J::O(
                Obj::new()
                    .put("resource", "Repository")
                    .put("code", "unprocessable")
                    .put("field", "data")
                    .put("message", format!("Transfers to {} need a transfer request, which is not available", target.login)),
            )]))),
            Err(TransferError::Storage(e)) => Err(e.into()),
        }
    })
    .await
}
