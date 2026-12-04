//! API resources: the JSON shapes the API returns (Laravel's JsonResource).
//! Models never go to the wire directly when they hold anything private (password hashes).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{
    http::middleware::auth::AuthUser,
    models::{
        order::{Order, OrderItem},
        user::User,
    },
    policies::{Permission, Role},
};

#[derive(Debug, Serialize)]
pub struct UserResource {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub permissions: &'static [Permission],
    pub is_active: bool,
    pub locale: String,
    pub currency: String,
    pub avatar_url: Option<String>,
    /// False for accounts created with Google that never set a password
    pub has_password: bool,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<User> for UserResource {
    fn from(u: User) -> Self {
        let role = u.role();
        Self {
            id: u.id,
            name: u.name,
            email: u.email,
            role,
            permissions: role.permissions(),
            is_active: u.is_active,
            locale: u.locale,
            currency: u.currency,
            avatar_url: u.avatar_url,
            has_password: u.password_hash.is_some(),
            last_login_at: u.last_login_at,
            created_at: u.created_at,
            updated_at: u.updated_at,
        }
    }
}

/// `/auth/me`: the caller, straight from the authenticated identity
#[derive(Debug, Serialize)]
pub struct MeResource {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub permissions: &'static [Permission],
    pub token_expires_at: DateTime<Utc>,
}

impl From<&AuthUser> for MeResource {
    fn from(u: &AuthUser) -> Self {
        Self {
            id: u.id,
            name: u.name.clone(),
            email: u.email.clone(),
            role: u.role,
            permissions: u.role.permissions(),
            token_expires_at: u.expires_at,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct TokenResource {
    pub token: String,
    pub token_type: &'static str,
    pub expires_at: DateTime<Utc>,
    pub user: UserResource,
}

#[derive(Debug, Serialize)]
pub struct OrderResource {
    #[serde(flatten)]
    pub order: Order,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<OrderItem>>,
}

/// `/auth/profile`: the user plus linked sign-in methods
#[derive(Debug, Serialize)]
pub struct ProfileResource {
    #[serde(flatten)]
    pub user: UserResource,
    pub google_linked: bool,
}
