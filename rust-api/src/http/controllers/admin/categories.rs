//! Back office: categories (`catalog.manage`).

use axum::{Json, extract::State, http::StatusCode};

use crate::{
    http::{
        controllers::{Id, admin::products::invalidate_catalog},
        middleware::auth::AuthUser,
        requests::CategoryRequest,
    },
    models::category::Category,
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        slug::slugify,
        validation::ValidatedJson,
    },
};

fn name_taken() -> AppError {
    AppError::field("name", "A category with this name already exists.")
}

pub async fn index(State(state): State<AppState>) -> AppResult<Json<Vec<Category>>> {
    Ok(Json(Category::all(&state.db).await?))
}

pub async fn store(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedJson(req): ValidatedJson<CategoryRequest>,
) -> AppResult<(StatusCode, Json<Category>)> {
    let id = Category::create(&state.db, &req.name, &slugify(&req.name)).await?.ok_or_else(name_taken)?;
    invalidate_catalog(&state, None).await;
    tracing::info!(user_id = user.id, category_id = id, "category created");
    Ok((StatusCode::CREATED, Json(Category::find(&state.db, id).await?.ok_or(AppError::NotFound)?)))
}

pub async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    Id(id): Id,
    ValidatedJson(req): ValidatedJson<CategoryRequest>,
) -> AppResult<Json<Category>> {
    let updated = Category::update(&state.db, id, &req.name, &slugify(&req.name)).await.map_err(|e| match &e {
        sqlx::Error::Database(db) if db.is_unique_violation() => name_taken(),
        _ => e.into(),
    })?;
    updated.ok_or(AppError::NotFound)?;
    invalidate_catalog(&state, None).await;
    tracing::info!(user_id = user.id, category_id = id, "category updated");
    Ok(Json(Category::find(&state.db, id).await?.ok_or(AppError::NotFound)?))
}

pub async fn destroy(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<StatusCode> {
    let in_use = Category::product_total(&state.db, id).await?;
    if in_use > 0 {
        return Err(AppError::Conflict(format!("This category still has {in_use} products. Move or delete them first.")));
    }
    let deleted = Category::delete(&state.db, id).await.map_err(|e| match &e {
        // A product was added since the count above (ON DELETE RESTRICT)
        sqlx::Error::Database(db) if db.is_foreign_key_violation() => {
            AppError::Conflict("This category still has products. Move or delete them first.".into())
        }
        _ => e.into(),
    })?;
    if !deleted {
        return Err(AppError::NotFound);
    }
    invalidate_catalog(&state, None).await;
    tracing::info!(user_id = user.id, category_id = id, "category deleted");
    Ok(StatusCode::NO_CONTENT)
}
