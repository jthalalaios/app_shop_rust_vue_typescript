use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};

use crate::{
    policies::Role,
    support::{pagination::Page, validation::escape_like},
};

#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub password_hash: String,
    pub role: String,
    pub is_active: bool,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const COLUMNS: &str = "id, name, email, password_hash, role, is_active, last_login_at, created_at, updated_at";

impl User {
    pub fn role(&self) -> Role {
        // The CHECK constraint guarantees a known value; least privilege if it ever were not
        Role::parse(&self.role).unwrap_or(Role::User)
    }

    pub async fn find(db: &PgPool, id: i64) -> sqlx::Result<Option<User>> {
        sqlx::query_as("SELECT id, name, email, password_hash, role, is_active, last_login_at, created_at, updated_at FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await
    }

    pub async fn find_by_email(db: &PgPool, email: &str) -> sqlx::Result<Option<User>> {
        sqlx::query_as("SELECT id, name, email, password_hash, role, is_active, last_login_at, created_at, updated_at FROM users WHERE email = $1")
            .bind(email)
            .fetch_optional(db)
            .await
    }

    /// `None` when the email is already taken (unique index; race free)
    pub async fn create(db: &PgPool, name: &str, email: &str, password_hash: &str, role: Role) -> sqlx::Result<Option<User>> {
        sqlx::query_as(
            "INSERT INTO users (name, email, password_hash, role) VALUES ($1, $2, $3, $4)
             ON CONFLICT (email) DO NOTHING
             RETURNING id, name, email, password_hash, role, is_active, last_login_at, created_at, updated_at",
        )
        .bind(name)
        .bind(email)
        .bind(password_hash)
        .bind(role.as_str())
        .fetch_optional(db)
        .await
    }

    pub async fn record_login(db: &PgPool, id: i64) -> sqlx::Result<()> {
        sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1").bind(id).execute(db).await?;
        Ok(())
    }

    pub async fn update_password(db: &PgPool, id: i64, password_hash: &str) -> sqlx::Result<()> {
        sqlx::query("UPDATE users SET password_hash = $2, updated_at = now() WHERE id = $1")
            .bind(id)
            .bind(password_hash)
            .execute(db)
            .await?;
        Ok(())
    }

    /// Partial update; `None` fields are left unchanged
    pub async fn update_access(db: &PgPool, id: i64, role: Option<Role>, is_active: Option<bool>) -> sqlx::Result<Option<User>> {
        sqlx::query_as(
            "UPDATE users SET role = COALESCE($2, role), is_active = COALESCE($3, is_active), updated_at = now()
             WHERE id = $1
             RETURNING id, name, email, password_hash, role, is_active, last_login_at, created_at, updated_at",
        )
        .bind(id)
        .bind(role.map(Role::as_str))
        .bind(is_active)
        .fetch_optional(db)
        .await
    }

    pub async fn paginate(db: &PgPool, filter: &UserFilter, page: Page) -> sqlx::Result<(Vec<User>, i64)> {
        let mut count = QueryBuilder::<Postgres>::new("SELECT count(*) FROM users");
        filter.push_where(&mut count);
        let total: i64 = count.build_query_scalar().fetch_one(db).await?;

        let mut list = QueryBuilder::<Postgres>::new(format!("SELECT {COLUMNS} FROM users"));
        filter.push_where(&mut list);
        list.push(" ORDER BY id DESC LIMIT ").push_bind(page.limit()).push(" OFFSET ").push_bind(page.offset());
        let users = list.build_query_as().fetch_all(db).await?;
        Ok((users, total))
    }
}

#[derive(Debug, Default)]
pub struct UserFilter {
    pub search: Option<String>,
    pub role: Option<Role>,
    pub is_active: Option<bool>,
}

impl UserFilter {
    fn push_where(&self, qb: &mut QueryBuilder<Postgres>) {
        qb.push(" WHERE TRUE");
        if let Some(term) = &self.search {
            // Same expression as users_search_trgm_idx, so the trigram index is used
            qb.push(" AND (name || ' ' || email) ILIKE ").push_bind(format!("%{}%", escape_like(term)));
        }
        if let Some(role) = self.role {
            qb.push(" AND role = ").push_bind(role.as_str());
        }
        if let Some(active) = self.is_active {
            qb.push(" AND is_active = ").push_bind(active);
        }
    }
}
