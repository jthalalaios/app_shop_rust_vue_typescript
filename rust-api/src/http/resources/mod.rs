//! API resources: the JSON shapes the API returns (Laravel's JsonResource).
//! Models never go to the wire directly when they hold anything private (password hashes).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{
    http::middleware::auth::AuthUser,
    models::{
        order::{Order, OrderItem},
        payment::Payment,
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
    /// When the owner confirmed the address; `None`: not verified yet (cannot sign in)
    pub email_verified_at: Option<DateTime<Utc>>,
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
            email_verified_at: u.email_verified_at,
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

/// Registration accepted: the account exists but must be verified before signing in
#[derive(Debug, Serialize)]
pub struct RegisteredResource {
    pub message: String,
    pub email: String,
    pub verification_required: bool,
    /// Seconds before another verification email may be requested
    pub resend_cooldown: u64,
}

/// A localised confirmation (verification sent / email verified)
#[derive(Debug, Serialize)]
pub struct NoticeResource {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resend_cooldown: Option<u64>,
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

#[derive(Debug, Serialize)]
pub struct PaymentResource {
    #[serde(flatten)]
    pub payment: Payment,
    /// For the payer's browser only (Stripe.js `confirmPayment`), while something is left to do
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
}
