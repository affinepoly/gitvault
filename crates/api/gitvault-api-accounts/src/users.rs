//! `app/api/users.rb`.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use gitvault_api::repos::RError;
use gitvault_api::shared::request::Authed;
use gitvault_core::auth::{account, Principal};
use gitvault_users::User;

use crate::body::{apply_repo_counts, user_hash, UserOpts, UserView};
use crate::common::*;
use crate::details::AccountDetails;
use crate::AccountsBackend;

/// `response_key` (users.rb:419-427): `read_user_private` (the account
/// itself, with `read:user` on a classic token; never a granular actor).
fn view_for(p: &Principal, user: &User) -> UserView {
    if p.person_id() == Some(user.id.0) && p.has_account_scope(&account::READ_USER_PRIVATE, &user_facts(user.id.0)) {
        UserView::Private
    } else {
        UserView::Full
    }
}

/// `access_allowed?(:read_user_plan, resource: user)` (users.rb:27):
/// `user_plan_reader` (the account itself; `user` scope or `plan: read`).
fn plan_for(p: &Principal, user: &User) -> bool {
    p.person_id() == Some(user.id.0) && p.has_account_scope(&account::READ_USER_PLAN, &user_facts(user.id.0))
}

/// users/get-authenticated (users.rb:19-36).
pub async fn get_authenticated<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let id = signed_in_user(&p)?;
        let user = user_by_id(&*b, id).await?.ok_or_else(RError::not_found)?;
        let view = view_for(&p, &user);
        let profile = b.details().profile(id);
        let opts = UserOpts {
            view,
            plan: plan_for(&p, &user),
            exclude_email: false,
            check_email_claimed: true,
        };
        let mut h = user_hash(&b.config().urls, &user, profile.as_ref(), opts);
        if let Some(c) = b.repo_counts(id, false) {
            apply_repo_counts(&mut h, &c);
        }
        Ok(obj(StatusCode::OK, &h))
    })
    .await
}

/// users/get-by-username (users.rb:230-263). Spammy and hidden accounts are
/// a 404 (`read_spammy_state`, users.rb:239-241; `hide_from_user?`).
pub async fn get_by_login<B: AccountsBackend>(
    State(b): State<Arc<B>>,
    Path(login): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    respond(&*b, async {
        let p = caller(&*b, &auth, &headers)?;
        let user = find_user(&*b, &login).await?;
        let viewer = match p.actor_id() {
            Some(id) => user_by_id(&*b, id).await?,
            None => None,
        };
        if user.hidden_from(viewer.as_ref(), false) {
            return Err(RError::not_found());
        }
        let view = view_for(&p, &user);
        let opts = UserOpts {
            view,
            plan: view == UserView::Private && plan_for(&p, &user),
            exclude_email: matches!(p, Principal::Anonymous),
            check_email_claimed: false,
        };
        let profile = b.details().profile(user.id.0);
        let mut h = user_hash(&b.config().urls, &user, profile.as_ref(), opts);
        if let Some(c) = b.repo_counts(user.id.0, false) {
            apply_repo_counts(&mut h, &c);
        }
        Ok(obj(StatusCode::OK, &h))
    })
    .await
}
