use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};

use crate::support::{pagination::Page, validation::escape_like};

/// A product as the API returns it (no secrets, so the row doubles as the resource)
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Product {
    pub id: i64,
    pub name: String,
    pub slug: String,
    /// Full text on detail endpoints, a short excerpt in listings
    pub description: String,
    pub price_cents: i64,
    pub stock: i32,
    pub image_url: Option<String>,
    pub is_active: bool,
    /// Optimistic-lock version: bumped by every write, including stock changes at checkout
    pub version: i32,
    pub category_id: i64,
    pub category_name: String,
    pub category_slug: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductSort {
    #[default]
    Newest,
    PriceAsc,
    PriceDesc,
    Name,
}

impl ProductSort {
    /// Static SQL per variant (never user text); the trailing id keeps paging deterministic
    fn order_by(self) -> &'static str {
        match self {
            ProductSort::Newest => " ORDER BY p.created_at DESC, p.id DESC",
            ProductSort::PriceAsc => " ORDER BY p.price_cents ASC, p.id ASC",
            ProductSort::PriceDesc => " ORDER BY p.price_cents DESC, p.id DESC",
            ProductSort::Name => " ORDER BY p.name ASC, p.id ASC",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ProductSort::Newest => "newest",
            ProductSort::PriceAsc => "price_asc",
            ProductSort::PriceDesc => "price_desc",
            ProductSort::Name => "name",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    #[default]
    Active,
    Inactive,
    All,
}

#[derive(Debug, Clone, Default)]
pub struct ProductFilter {
    pub search: Option<String>,
    pub category_id: Option<i64>,
    pub min_price_cents: Option<i64>,
    pub max_price_cents: Option<i64>,
    pub in_stock: bool,
    pub visibility: Visibility,
    pub sort: ProductSort,
}

impl ProductFilter {
    /// Canonical form for cache keys: equal filters give equal keys
    pub fn cache_fragment(&self) -> String {
        format!(
            "s={}|c={}|min={}|max={}|stock={}|v={:?}|o={}",
            self.search.as_deref().map(str::to_lowercase).unwrap_or_default(),
            self.category_id.map(|v| v.to_string()).unwrap_or_default(),
            self.min_price_cents.map(|v| v.to_string()).unwrap_or_default(),
            self.max_price_cents.map(|v| v.to_string()).unwrap_or_default(),
            self.in_stock,
            self.visibility,
            self.sort.as_str(),
        )
    }

    fn push_where(&self, qb: &mut QueryBuilder<Postgres>) {
        qb.push(" WHERE TRUE");
        match self.visibility {
            Visibility::Active => {
                qb.push(" AND p.is_active");
            }
            Visibility::Inactive => {
                qb.push(" AND NOT p.is_active");
            }
            Visibility::All => {}
        }
        if let Some(id) = self.category_id {
            qb.push(" AND p.category_id = ").push_bind(id);
        }
        if let Some(term) = &self.search {
            qb.push(" AND p.name ILIKE ").push_bind(format!("%{}%", escape_like(term)));
        }
        if let Some(min) = self.min_price_cents {
            qb.push(" AND p.price_cents >= ").push_bind(min);
        }
        if let Some(max) = self.max_price_cents {
            qb.push(" AND p.price_cents <= ").push_bind(max);
        }
        if self.in_stock {
            qb.push(" AND p.stock > 0");
        }
    }
}

/// Listing excerpt: cards do not need 5,000 characters of description
const LIST_COLUMNS: &str = "p.id, p.name, p.slug, left(p.description, 180) AS description, p.price_cents, p.stock,
    p.image_url, p.is_active, p.version, p.category_id, c.name AS category_name, c.slug AS category_slug, p.created_at, p.updated_at";

const DETAIL_SQL: &str = "SELECT p.id, p.name, p.slug, p.description, p.price_cents, p.stock, p.image_url, p.is_active,
        p.version, p.category_id, c.name AS category_name, c.slug AS category_slug, p.created_at, p.updated_at
     FROM products p JOIN categories c ON c.id = p.category_id WHERE p.id = $1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateOutcome {
    Updated,
    /// The row changed since the client read it (version mismatch)
    Stale,
    Missing,
}

#[derive(Debug, Clone)]
pub struct ProductInput {
    pub category_id: i64,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub price_cents: i64,
    pub stock: i32,
    pub image_url: Option<String>,
    pub is_active: bool,
}

impl Product {
    pub async fn paginate(db: &PgPool, filter: &ProductFilter, page: Page) -> sqlx::Result<(Vec<Product>, i64)> {
        let mut count = QueryBuilder::<Postgres>::new("SELECT count(*) FROM products p");
        filter.push_where(&mut count);
        let total: i64 = count.build_query_scalar().fetch_one(db).await?;

        if i64::from(page.page - 1) * i64::from(page.per_page) >= total {
            return Ok((Vec::new(), total));
        }

        let mut list = QueryBuilder::<Postgres>::new(format!(
            "SELECT {LIST_COLUMNS} FROM products p JOIN categories c ON c.id = p.category_id"
        ));
        filter.push_where(&mut list);
        list.push(filter.sort.order_by());
        list.push(" LIMIT ").push_bind(page.limit()).push(" OFFSET ").push_bind(page.offset());
        let rows = list.build_query_as().fetch_all(db).await?;
        Ok((rows, total))
    }

    pub async fn find(db: &PgPool, id: i64) -> sqlx::Result<Option<Product>> {
        sqlx::query_as(DETAIL_SQL).bind(id).fetch_optional(db).await
    }

    pub async fn create(db: &PgPool, input: &ProductInput, created_by: i64) -> sqlx::Result<i64> {
        sqlx::query_scalar(
            "INSERT INTO products (category_id, name, slug, description, price_cents, stock, image_url, is_active, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
        )
        .bind(input.category_id)
        .bind(&input.name)
        .bind(&input.slug)
        .bind(&input.description)
        .bind(input.price_cents)
        .bind(input.stock)
        .bind(&input.image_url)
        .bind(input.is_active)
        .bind(created_by)
        .fetch_one(db)
        .await
    }

    /// Optimistic update: with `expected_version`, only applies if nobody (another editor, a
    /// checkout taking stock) wrote the row since the form was loaded.
    pub async fn update(
        db: &PgPool,
        id: i64,
        input: &ProductInput,
        expected_version: Option<i32>,
    ) -> sqlx::Result<UpdateOutcome> {
        let result = sqlx::query(
            "UPDATE products SET category_id = $2, name = $3, slug = $4, description = $5, price_cents = $6,
                 stock = $7, image_url = $8, is_active = $9, version = version + 1, updated_at = now()
             WHERE id = $1 AND ($10::int IS NULL OR version = $10)",
        )
        .bind(id)
        .bind(input.category_id)
        .bind(&input.name)
        .bind(&input.slug)
        .bind(&input.description)
        .bind(input.price_cents)
        .bind(input.stock)
        .bind(&input.image_url)
        .bind(input.is_active)
        .bind(expected_version)
        .execute(db)
        .await?;
        if result.rows_affected() == 1 {
            return Ok(UpdateOutcome::Updated);
        }
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM products WHERE id = $1)").bind(id).fetch_one(db).await?;
        Ok(if exists { UpdateOutcome::Stale } else { UpdateOutcome::Missing })
    }

    pub async fn delete(db: &PgPool, id: i64) -> sqlx::Result<bool> {
        Ok(sqlx::query("DELETE FROM products WHERE id = $1").bind(id).execute(db).await?.rows_affected() == 1)
    }
}
