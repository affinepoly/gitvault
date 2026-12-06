//! `app/api/user_emails.rb`.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{json, Value};

use gitvault_api::repos::RError;
use gitvault_api::shared::request::Authed;
use gitvault_core::auth::account;
use gitvault_users::{UserEmail, UserId, UserStore, UsersError};

use crate::body::email_hash;

use crate::common::*;
use crate::AccountsBackend;

const NOT_STRINGS: &str = "Emails must be an Array of String values.";

async fn emails_of<B: AccountsBackend>(b: &B, user: u64) -> Res<Vec<UserEmail>> {
    let mut list = b.users().store.emails(UserId(user)).await.map_err(|e| storage(&e))?;
    list.sort_by_key(|e| e.id);
    Ok(list)
}

/// users/list-emails-for-authenticated-user (user_emails.rb:8-23).
pub async fn list<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let id = scoped_user(&p, &account::LIST_USER_EMAILS)?;
        let all: Vec<_> = emails_of(&*b, id).await?.iter().map(email_hash).collect();
        let url = format!("{}/user/emails", b.config().urls.api_base);
        let (page, link) = paginate(&all, &q, url, raw.as_deref());
        Ok(with_link(list_response(&page), link))
    })
    .await
}

fn list_response(items: &[crate::json::Obj]) -> Response {
    json_list(StatusCode::OK, items)
}

/// `data.is_a?(Hash) ? data["emails"] : Array(data)` (user_emails.rb:75-76).
fn requested_emails(data: Option<Value>) -> Option<Value> {
    match data {
        Some(Value::Object(mut m)) => m.remove("emails"),
        None | Some(Value::Null) => Some(Value::Array(vec![])),
        Some(Value::Array(a)) => Some(Value::Array(a)),
        Some(other) => Some(Value::Array(vec![other])),
    }
}

/// Ruby `blank?` for a decoded JSON value.
fn blank(v: &Option<Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(m)) => m.is_empty(),
        _ => false,
    }
}

/// `api_error(:User, :email, :invalid, value: bogus)`. Legacy writes
/// `value` first; `RError` serializes error objects with sorted keys, as
/// `gitvault_api::repos` does for its validation errors.
fn invalid_email_error(value: &Value) -> Value {
    json!({ "value": value, "resource": "User", "field": "email", "code": "invalid" })
}

/// The list of address strings, or the legacy 422.
fn string_list(v: Option<Value>, require_array: bool) -> Res<Vec<String>> {
    if blank(&v) || (require_array && !matches!(v, Some(Value::Array(_)))) {
        return Err(RError::new(422, NOT_STRINGS));
    }
    let items = match v {
        Some(Value::Array(a)) => a,
        Some(other) => vec![other],
        None => vec![],
    };
    if let Some(bogus) = items.iter().find(|e| !e.is_string()) {
        return Err(RError::new(422, NOT_STRINGS).with_errors(vec![invalid_email_error(bogus)]));
    }
    Ok(items.into_iter().filter_map(|e| e.as_str().map(str::to_owned)).collect())
}

/// users/add-email-for-authenticated-user (user_emails.rb:53-103). SCIM,
/// LDAP and EMU refusals (:60-70) and the sanctioned/disposable messages
/// (:94-99) are not modelled.
pub async fn add<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let id = scoped_user(&p, &account::WRITE_USER_EMAILS)?;
        let emails = string_list(requested_emails(parse_body(&body)?), true)?;
        for e in &emails {
            match b.users().add_email(UserId(id), e).await {
                Ok(_) => {}
                Err(UsersError::Storage(s)) => return Err(storage(&s)),
                Err(_) => return Err(RError::status(422)),
            }
        }
        let all: Vec<_> = emails_of(&*b, id).await?.iter().map(email_hash).collect();
        Ok(json_list(StatusCode::CREATED, &all))
    })
    .await
}

/// users/delete-email-for-authenticated-user (user_emails.rb:110-151).
pub async fn delete<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let id = scoped_user(&p, &account::WRITE_USER_EMAILS)?;
        let emails = string_list(requested_emails(parse_body(&body)?), false)?;
        for e in &emails {
            let current = emails_of(&*b, id).await?;
            if current.len() == 1 {
                return Err(RError::new(422, "Cannot delete last email address")
                    .with_errors(vec![invalid_email_error(&Value::from(e.as_str()))]));
            }
            // `remove_email` returns false for an unknown address or a
            // protected primary (user.rb:1438-1452).
            let target = current.iter().find(|x| x.email == *e).ok_or_else(RError::not_found)?;
            match b.users().remove_email(UserId(id), target.id).await {
                Ok(()) => {}
                Err(UsersError::Storage(s)) => return Err(storage(&s)),
                Err(_) => return Err(RError::not_found()),
            }
        }
        Ok(empty(StatusCode::NO_CONTENT))
    })
    .await
}

/// users/set-primary-email-visibility-for-authenticated-user
/// (user_emails.rb:158-188). The EMU refusal (:170-172) is not modelled.
pub async fn visibility<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    respond(&*b, async {
        if !b.config().stealth_email_enabled {
            return Err(RError::new(422, "Email visibility cannot be toggled in this environment."));
        }
        let p = caller(&*b, &auth, &headers)?;
        let id = scoped_user(&p, &account::WRITE_USER_EMAILS)?;
        let data = parse_object(&body)?;
        let wanted = match data.get("visibility") {
            None | Some(Value::Null) => return Err(invalid("\"visibility\" wasn't supplied.")),
            Some(Value::String(s)) if s == "public" || s == "private" => s.clone(),
            Some(other) => {
                return Err(invalid(&format!(
                    "For 'properties/visibility', {other} is not one of [\"public\", \"private\"]."
                )))
            }
        };
        let mut all = emails_of(&*b, id).await?;
        let Some(primary) = all.iter_mut().find(|e| e.is_primary()) else {
            return Err(RError::not_found());
        };
        let current = if primary.public { "public" } else { "private" };
        if current == wanted {
            return Err(RError::new(422, "Email visibility is unchanged."));
        }
        primary.public = !primary.public;
        let toggled = primary.clone();
        b.users().store.replace_emails(UserId(id), &all).await.map_err(|_| RError::status(422))?;
        Ok(json_list(StatusCode::OK, &[email_hash(&toggled)]))
    })
    .await
}
