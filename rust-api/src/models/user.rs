use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgExecutor, PgPool, Postgres, QueryBuilder};

use crate::{
    policies::Role,
    support::{i18n::Locale, pagination::Page, validation::escape_like},
};

#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    /// `None` for accounts created through Google that never set a password
    pub password_hash: Option<String>,
    pub role: String,
    pub is_active: bool,
    pub locale: String,
    pub currency: String,
    pub avatar_url: Option<String>,
    /// `None` until the owner confirms the address (password registrations)
    pub email_verified_at: Option<DateTime<Utc>>,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Every column of `User`, in one place (bpchar `currency` is trimmed to text for decoding)
macro_rules! user_columns {
    () => {
        "id, name, email, password_hash, role, is_active, locale, currency::text AS currency, avatar_url,
    email_verified_at, last_login_at, created_at, updated_at"
    };
}
pub(crate) use user_columns;
pub const COLUMNS: &str = user_columns!();

impl User {
    pub fn role(&self) -> Role {
        // The CHECK constraint guarantees a known value; least privilege if it ever were not
        Role::parse(&self.role).unwrap_or(Role::User)
    }

    pub async fn find(db: &PgPool, id: i64) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!("SELECT ", user_columns!(), " FROM users WHERE id = $1")).bind(id).fetch_optional(db).await
    }

    pub async fn find_by_email(db: &PgPool, email: &str) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!("SELECT ", user_columns!(), " FROM users WHERE email = $1")).bind(email).fetch_optional(db).await
    }

    /// A password account, unverified until its owner follows the emailed link.
    /// `None` when the email is already taken (unique index; race free).
    pub async fn create<'c>(
        db: impl PgExecutor<'c>,
        name: &str,
        email: &str,
        password_hash: &str,
        role: Role,
        locale: Locale,
        currency: &str,
    ) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!(
            "INSERT INTO users (name, email, password_hash, role, locale, currency) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (email) DO NOTHING
             RETURNING ",
            user_columns!()
        ))
        .bind(name)
        .bind(email)
        .bind(password_hash)
        .bind(role.as_str())
        .bind(locale.as_str())
        .bind(currency)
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

    /// Partial update of the UI preferences. `Ok(None)`: the user does not exist. The
    /// currency foreign key rejects unknown codes (mapped to a field error by the caller).
    pub async fn update_preferences(
        db: &PgPool,
        id: i64,
        locale: Option<Locale>,
        currency: Option<&str>,
    ) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!(
            "UPDATE users SET locale = COALESCE($2, locale), currency = COALESCE($3, currency), updated_at = now()
             WHERE id = $1
             RETURNING ",
            user_columns!()
        ))
        .bind(id)
        .bind(locale.map(Locale::as_str))
        .bind(currency)
        .fetch_optional(db)
        .await
    }

    /// Partial update; `None` fields are left unchanged
    pub async fn update_access(db: &PgPool, id: i64, role: Option<Role>, is_active: Option<bool>) -> sqlx::Result<Option<User>> {
        sqlx::query_as(concat!(
            "UPDATE users SET role = COALESCE($2, role), is_active = COALESCE($3, is_active), updated_at = now()
             WHERE id = $1
             RETURNING ",
            user_columns!()
        ))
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
