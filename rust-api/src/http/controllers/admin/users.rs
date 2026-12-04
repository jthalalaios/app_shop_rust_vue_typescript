//! Back office: user administration (`users.view` / `users.manage`: admins).

use axum::{Json, extract::State};

use crate::{
    http::{
        controllers::Id,
        middleware::auth::AuthUser,
        requests::{UpdateUserRequest, UserIndexQuery},
        resources::UserResource,
    },
    models::user::{User, UserFilter},
    services::auth,
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        pagination::{Page, Paginated},
        validation::{ValidatedJson, ValidatedQuery},
    },
};

pub async fn index(
    State(state): State<AppState>,
    ValidatedQuery(q): ValidatedQuery<UserIndexQuery>,
) -> AppResult<Json<Paginated<UserResource>>> {
    let page = Page::new(q.page, q.per_page);
    let filter = UserFilter { search: q.search, role: q.role, is_active: q.is_active };
    let (users, total) = User::paginate(&state.db, &filter, page).await?;
    Ok(Json(Paginated::new(users, page, total).map(UserResource::from)))
}

pub async fn update(
    State(state): State<AppState>,
    actor: AuthUser,
    Id(id): Id,
    ValidatedJson(req): ValidatedJson<UpdateUserRequest>,
) -> AppResult<Json<UserResource>> {
    // An admin can never lock themselves out (and there is always at least one admin left)
    if id == actor.id {
        return Err(AppError::Forbidden("You cannot change your own role or status."));
    }
    if req.role.is_none() && req.is_active.is_none() {
        return Err(AppError::field("role", "Provide a role or an active status to change."));
    }

    let user = User::update_access(&state.db, id, req.role, req.is_active).await?.ok_or(AppError::NotFound)?;

    if req.is_active == Some(false) {
        // Disabled: every session ends now
        auth::revoke_user_tokens(&state, id, None).await?;
    } else {
        // New role applies on the very next request
        auth::forget_user_identities(&state, id).await?;
    }
    tracing::info!(actor_id = actor.id, user_id = id, role = ?req.role, is_active = ?req.is_active, "user access changed");
    Ok(Json(user.into()))
}
