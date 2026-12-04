//! Back office: product management (`catalog.manage`: operators and admins).

use axum::{Json, extract::State, http::StatusCode};

use crate::{
    http::{
        controllers::{
            Id,
            catalog::{CATEGORIES_KEY, product_filter, product_key},
        },
        middleware::auth::AuthUser,
        requests::{ProductIndexQuery, ProductRequest},
    },
    models::{
        category::Category,
        product::{Product, ProductInput, UpdateOutcome, Visibility},
    },
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        pagination::Paginated,
        slug::slugify,
        validation::{ValidatedJson, ValidatedQuery},
    },
};

/// Every catalog write: orphan cached listings, drop the product and category caches
pub async fn invalidate_catalog(state: &AppState, product_id: Option<i64>) {
    state.cache.bump("products").await;
    let mut keys = vec![CATEGORIES_KEY.to_owned()];
    if let Some(id) = product_id {
        keys.push(product_key(id));
    }
    state.cache.forget(&keys).await;
}

async fn input(state: &AppState, req: ProductRequest) -> AppResult<ProductInput> {
    if !Category::exists(&state.db, req.category_id).await? {
        return Err(AppError::field("category_id", "validation.category_invalid"));
    }
    Ok(ProductInput {
        category_id: req.category_id,
        slug: slugify(&req.name),
        name: req.name,
        description: req.description,
        price_cents: req.price_cents,
        stock: req.stock,
        image_url: req.image_url,
        is_active: req.is_active,
    })
}

/// A category deleted between the check above and the write
fn map_fk(err: sqlx::Error) -> AppError {
    match &err {
        sqlx::Error::Database(db) if db.is_foreign_key_violation() => {
            AppError::field("category_id", "validation.category_invalid")
        }
        _ => err.into(),
    }
}

pub async fn index(
    State(state): State<AppState>,
    ValidatedQuery(q): ValidatedQuery<ProductIndexQuery>,
) -> AppResult<Json<Paginated<Product>>> {
    let visibility = q.status.unwrap_or(Visibility::All);
    let (filter, page) = product_filter(q, visibility)?;
    let (rows, total) = Product::paginate(&state.db, &filter, page).await?;
    Ok(Json(Paginated::new(rows, page, total)))
}

pub async fn show(State(state): State<AppState>, Id(id): Id) -> AppResult<Json<Product>> {
    Ok(Json(Product::find(&state.db, id).await?.ok_or(AppError::NotFound)?))
}

pub async fn store(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedJson(req): ValidatedJson<ProductRequest>,
) -> AppResult<(StatusCode, Json<Product>)> {
    let input = input(&state, req).await?;
    let id = Product::create(&state.db, &input, user.id).await.map_err(map_fk)?;
    invalidate_catalog(&state, Some(id)).await;
    tracing::info!(user_id = user.id, product_id = id, "product created");
    let product = Product::find(&state.db, id).await?.ok_or(AppError::NotFound)?;
    Ok((StatusCode::CREATED, Json(product)))
}

pub async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    Id(id): Id,
    ValidatedJson(req): ValidatedJson<ProductRequest>,
) -> AppResult<Json<Product>> {
    let expected_version = req.version;
    let input = input(&state, req).await?;
    match Product::update(&state.db, id, &input, expected_version).await.map_err(map_fk)? {
        UpdateOutcome::Updated => {}
        UpdateOutcome::Missing => return Err(AppError::NotFound),
        // Someone else saved, or a checkout took stock, since this form was loaded
        UpdateOutcome::Stale => return Err(AppError::conflict("products.stale")),
    }
    invalidate_catalog(&state, Some(id)).await;
    tracing::info!(user_id = user.id, product_id = id, "product updated");
    Ok(Json(Product::find(&state.db, id).await?.ok_or(AppError::NotFound)?))
}

pub async fn destroy(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<StatusCode> {
    // Order lines keep their name / price snapshot (product_id becomes NULL)
    if !Product::delete(&state.db, id).await? {
        return Err(AppError::NotFound);
    }
    invalidate_catalog(&state, Some(id)).await;
    tracing::info!(user_id = user.id, product_id = id, "product deleted");
    Ok(StatusCode::NO_CONTENT)
}
