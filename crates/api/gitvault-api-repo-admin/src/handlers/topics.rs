//! Repository topics (app/api/topics.rb).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_core::auth::Action;
use gitvault_repo_admin::topic::{self, TopicError, TopicStore};

use super::{doc, run};
use crate::access::{control, find_repo, viewer, who, Deny};
use crate::error::Fail;
use crate::input::{LinkSchema, Ty};
use crate::json::{Obj, J};
use crate::serial::{ok, paginate, with_link};
use crate::RepoAdminBackend;

/// `topic` link `replace-legacy` (schemas/v3/schemas/topic.json).
const REPLACE: LinkSchema = LinkSchema {
    fragment: "links/0/schema",
    types: &[Ty::Object],
    properties: &[("names", Ty::Arr, Some(Ty::Str))],
    required: &["names"],
    any_of_required: &[],
    closed: false,
};

/// `graphql_repository_topics_array` (serializer/topics_dependency.rb:28).
fn names_body(names: &[String]) -> Obj {
    Obj::new().put("names", J::A(names.iter().map(|n| J::from(n.as_str())).collect()))
}

/// GET /repositories/{id}/topics (topics.rb:24): readable repository; one
/// page of topics.
pub async fn get<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::GET_TOPICS, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::ReadRefs, &repo, Deny::default())?;
        let names = b.topics().list(repo.id).await?;
        let (page, link) = paginate(&*b, names, &format!("/repositories/{}/topics", repo.id.get()), q.as_deref());
        Ok(with_link(ok(&names_body(&page)), link))
    })
    .await
}

/// PUT /repositories/{id}/topics (topics.rb:61). `manage_topics` is the
/// maintain role in legacy; here it is administration (see the crate gaps).
/// Names are lower-cased before validation; refusals are 422 with the
/// GraphQL error messages as `errors`.
pub async fn replace<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::REPLACE_TOPICS, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::AdminRepo, &repo, Deny::default())?;
        let data = REPLACE.receive(&body)?;
        let names: Vec<String> = data
            .get("names")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_lowercase).collect())
            .unwrap_or_default();
        match topic::replace(b.topics(), b.events(), repo.id, &names, viewer(&p).unwrap_or(0)).await {
            Ok(applied) => Ok(ok(&names_body(&applied))),
            Err(TopicError::Invalid { messages, .. }) => {
                Err(Fail::status(422).with_errors(J::A(messages.into_iter().map(J::from).collect())))
            }
            Err(TopicError::Storage(e)) => Err(e.into()),
        }
    })
    .await
}
