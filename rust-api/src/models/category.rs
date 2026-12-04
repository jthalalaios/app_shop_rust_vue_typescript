use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};

/// Categories are few and read on every catalog page: the whole list is cached
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub slug: String,
    /// Active products in the category
    pub product_count: i64,
    pub created_at: DateTime<Utc>,
}

impl Category {
    pub async fn all(db: &PgPool) -> sqlx::Result<Vec<Category>> {
        sqlx::query_as(
            "SELECT c.id, c.name, c.slug, c.created_at,
                (SELECT count(*) FROM products p WHERE p.category_id = c.id AND p.is_active) AS product_count
             FROM categories c ORDER BY c.name",
        )
        .fetch_all(db)
        .await
    }

    pub async fn find(db: &PgPool, id: i64) -> sqlx::Result<Option<Category>> {
        sqlx::query_as(
            "SELECT c.id, c.name, c.slug, c.created_at,
                (SELECT count(*) FROM products p WHERE p.category_id = c.id AND p.is_active) AS product_count
             FROM categories c WHERE c.id = $1",
        )
        .bind(id)
        .fetch_optional(db)
        .await
    }

    pub async fn exists(db: &PgPool, id: i64) -> sqlx::Result<bool> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM categories WHERE id = $1)").bind(id).fetch_one(db).await
    }

    /// `None` when the slug is taken
    pub async fn create(db: &PgPool, name: &str, slug: &str) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar("INSERT INTO categories (name, slug) VALUES ($1, $2) ON CONFLICT (slug) DO NOTHING RETURNING id")
            .bind(name)
            .bind(slug)
            .fetch_optional(db)
            .await
    }

    /// `Ok(None)` when the category does not exist; `Err` with a unique violation when the slug is taken
    pub async fn update(db: &PgPool, id: i64, name: &str, slug: &str) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar("UPDATE categories SET name = $2, slug = $3, updated_at = now() WHERE id = $1 RETURNING id")
            .bind(id)
            .bind(name)
            .bind(slug)
            .fetch_optional(db)
            .await
    }

    pub async fn product_total(db: &PgPool, id: i64) -> sqlx::Result<i64> {
        sqlx::query_scalar("SELECT count(*) FROM products WHERE category_id = $1").bind(id).fetch_one(db).await
    }

    pub async fn delete(db: &PgPool, id: i64) -> sqlx::Result<bool> {
        Ok(sqlx::query("DELETE FROM categories WHERE id = $1").bind(id).execute(db).await?.rows_affected() == 1)
    }
}
