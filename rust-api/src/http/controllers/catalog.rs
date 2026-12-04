//! Public storefront: categories and products. Read heavy, so responses are cached in Redis.
//!
//! Product listings are cached per (filters, page) under a version number that every catalog
//! write bumps. Stock shown in listings may lag by up to CATALOG_CACHE_TTL_SECONDS after a
//! purchase; that is only a display value: checkout always re-checks stock under a row lock.

use axum::{Json, extract::State};
use sha2::{Digest, Sha256};

use crate::{
    http::{controllers::Id, requests::ProductIndexQuery},
    models::{
        category::Category,
        product::{Product, ProductFilter, Visibility},
    },
    services::cache,
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        pagination::{Page, Paginated},
        validation::ValidatedQuery,
    },
};

pub const CATEGORIES_KEY: &str = "shop:categories:all";
const CATEGORIES_TTL: u64 = 300;

pub fn product_key(id: i64) -> String {
    cache::key(format_args!("product:{id}"))
}

pub async fn categories(State(state): State<AppState>) -> AppResult<Json<Vec<Category>>> {
    if let Some(hit) = state.cache.get_json::<Vec<Category>>(CATEGORIES_KEY).await {
        return Ok(Json(hit));
    }
    let categories = Category::all(&state.db).await?;
    state.cache.put_json(CATEGORIES_KEY, &categories, CATEGORIES_TTL).await;
    Ok(Json(categories))
}

/// Builds the filter shared by the storefront and back-office listings
pub fn product_filter(q: ProductIndexQuery, visibility: Visibility) -> AppResult<(ProductFilter, Page)> {
    if let (Some(min), Some(max)) = (q.min_price, q.max_price)
        && min > max
    {
        return Err(AppError::field("max_price", "The maximum price must be greater than the minimum price."));
    }
    let filter = ProductFilter {
        search: q.search,
        category_id: q.category_id,
        min_price_cents: q.min_price,
        max_price_cents: q.max_price,
        in_stock: q.in_stock.unwrap_or(false),
        visibility,
        sort: q.sort.unwrap_or_default(),
    };
    Ok((filter, Page::new(q.page, q.per_page)))
}

pub async fn products(
    State(state): State<AppState>,
    ValidatedQuery(q): ValidatedQuery<ProductIndexQuery>,
) -> AppResult<Json<Paginated<Product>>> {
    // The storefront never shows inactive products, whatever `status` says
    let (filter, page) = product_filter(q, Visibility::Active)?;
    let ttl = state.config.catalog_cache_ttl_secs;

    let key = match state.cache.version("products").await {
        Some(version) if ttl > 0 => {
            let digest = hex::encode(&Sha256::digest(filter.cache_fragment().as_bytes())[..16]);
            Some(cache::key(format_args!("products:v{version}:{digest}:{}:{}", page.page, page.per_page)))
        }
        _ => None,
    };
    if let Some(key) = &key
        && let Some(hit) = state.cache.get_json::<Paginated<Product>>(key).await
    {
        return Ok(Json(hit));
    }

    let (rows, total) = Product::paginate(&state.db, &filter, page).await?;
    let result = Paginated::new(rows, page, total);
    if let Some(key) = &key {
        state.cache.put_json(key, &result, ttl).await;
    }
    Ok(Json(result))
}

pub async fn product(State(state): State<AppState>, Id(id): Id) -> AppResult<Json<Product>> {
    let key = product_key(id);
    if let Some(hit) = state.cache.get_json::<Product>(&key).await {
        return Ok(Json(hit));
    }
    let product = Product::find(&state.db, id).await?.filter(|p| p.is_active).ok_or(AppError::NotFound)?;
    state.cache.put_json(&key, &product, state.config.catalog_cache_ttl_secs).await;
    Ok(Json(product))
}
