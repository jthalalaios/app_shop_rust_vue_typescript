//! Form requests: every input the API accepts, with its validation rules.
//! Unknown JSON fields are rejected (`deny_unknown_fields`), so a client can never sneak in
//! `role` or `price` where it is not expected (mass assignment).

use serde::{Deserialize, Serialize};
use validator::{Validate, ValidationError};

use crate::{
    models::{
        order::OrderStatus,
        payment::PaymentStatus,
        product::{ProductSort, Visibility},
        support::{ConversationStatus, SupportScope},
    },
    policies::Role,
    services::passwords::{MAX_LENGTH as PW_MAX, MIN_LENGTH as PW_MIN},
    support::{
        i18n::Locale,
        validation::{FormRequest, sanitize_text, trim, trim_opt},
    },
};

// ------------------------------------------------------------------------------- auth

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct RegisterRequest {
    #[validate(length(min = 2, max = 100, message = "validation.name_between"))]
    pub name: String,
    #[validate(email(message = "validation.email_invalid"), length(max = 254, message = "validation.email_max"))]
    pub email: String,
    #[validate(length(min = PW_MIN, max = PW_MAX, message = "validation.password_between"))]
    pub password: String,
    /// The display currency picked before signing up; kept on the new account when offered
    #[validate(custom(function = "currency_code"))]
    pub currency: Option<String>,
}

impl FormRequest for RegisterRequest {
    fn prepare(&mut self) {
        trim(&mut self.name);
        self.email = self.email.trim().to_lowercase();
        trim_opt(&mut self.currency);
        if let Some(c) = self.currency.as_mut() {
            c.make_ascii_uppercase();
        }
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    #[validate(length(min = 3, max = 254, message = "validation.email_required"))]
    pub email: String,
    #[validate(length(min = 1, max = PW_MAX, message = "validation.password_required"))]
    pub password: String,
    /// Label for the token ("Chrome on Windows"), shown nowhere sensitive
    #[validate(length(max = 100, message = "validation.device_name_max"))]
    pub device_name: Option<String>,
}

impl FormRequest for LoginRequest {
    fn prepare(&mut self) {
        self.email = self.email.trim().to_lowercase();
        trim_opt(&mut self.device_name);
    }
}

/// The token from an emailed verification link
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct VerifyEmailRequest {
    #[validate(length(min = 1, max = 128, message = "auth.verification.invalid"))]
    pub token: String,
}

impl FormRequest for VerifyEmailRequest {
    fn prepare(&mut self) {
        trim(&mut self.token);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ResendVerificationRequest {
    #[validate(email(message = "validation.email_invalid"), length(max = 254, message = "validation.email_max"))]
    pub email: String,
}

impl FormRequest for ResendVerificationRequest {
    fn prepare(&mut self) {
        self.email = self.email.trim().to_lowercase();
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ChangePasswordRequest {
    /// Required when the account already has a password (accounts created with Google may
    /// set their first password without one)
    #[validate(length(min = 1, max = PW_MAX, message = "validation.current_password_required"))]
    pub current_password: Option<String>,
    #[validate(length(min = PW_MIN, max = PW_MAX, message = "validation.password_between"))]
    pub password: String,
}

impl FormRequest for ChangePasswordRequest {}

fn currency_code(code: &str) -> Result<(), ValidationError> {
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(())
    } else {
        Err(ValidationError::new("currency").with_message("validation.currency_invalid".into()))
    }
}

/// A positive decimal as the API writes rates ("1.0825", "174.0015")
fn decimal_rate(raw: &str) -> Result<(), ValidationError> {
    let valid = raw.len() <= 40
        && raw.split_once('.').map_or(!raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()), |(int, frac)| {
            !int.is_empty() && !frac.is_empty() && int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit())
        });
    if valid { Ok(()) } else { Err(ValidationError::new("rate").with_message("validation.rate_invalid".into())) }
}

/// UI preferences that follow the user across devices
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdatePreferencesRequest {
    pub locale: Option<Locale>,
    #[validate(custom(function = "currency_code"))]
    pub currency: Option<String>,
}

impl FormRequest for UpdatePreferencesRequest {
    fn prepare(&mut self) {
        trim_opt(&mut self.currency);
        if let Some(c) = self.currency.as_mut() {
            c.make_ascii_uppercase();
        }
    }
}

/// `/auth/google/redirect?redirect=/orders/12`: where to land after signing in
#[derive(Debug, Deserialize, Validate)]
pub struct GoogleRedirectQuery {
    #[validate(length(max = 500, message = "validation.redirect_invalid"))]
    pub redirect: Option<String>,
    /// Link ticket (`POST /auth/google/link`): link Google to the signed-in account
    #[validate(length(max = 100))]
    pub link: Option<String>,
    /// Interface language for Google's consent screen and for a new account
    #[validate(length(max = 10))]
    pub lang: Option<String>,
}

impl FormRequest for GoogleRedirectQuery {}

/// Google's callback. Not `deny_unknown_fields`: Google adds parameters of its own
/// (`scope`, `authuser`, `prompt`, `hd`, ...).
#[derive(Debug, Deserialize, Validate)]
pub struct GoogleCallbackQuery {
    #[validate(length(max = 2048))]
    pub code: Option<String>,
    #[validate(length(max = 256))]
    pub state: Option<String>,
    #[validate(length(max = 256))]
    pub error: Option<String>,
}

impl FormRequest for GoogleCallbackQuery {}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct GoogleExchangeRequest {
    #[validate(length(min = 20, max = 100, message = "auth.oauth.code_invalid"))]
    pub code: String,
    #[validate(length(max = 100, message = "validation.device_name_max"))]
    pub device_name: Option<String>,
}

impl FormRequest for GoogleExchangeRequest {
    fn prepare(&mut self) {
        trim(&mut self.code);
        trim_opt(&mut self.device_name);
    }
}

// ---------------------------------------------------------------------------- catalog

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ProductIndexQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    #[validate(length(max = 100, message = "validation.search_max"))]
    pub search: Option<String>,
    #[validate(range(min = 1, message = "validation.category_invalid"))]
    pub category_id: Option<i64>,
    #[validate(range(min = 0, message = "validation.min_price_positive"))]
    pub min_price: Option<i64>,
    #[validate(range(min = 0, message = "validation.max_price_positive"))]
    pub max_price: Option<i64>,
    pub in_stock: Option<bool>,
    pub sort: Option<ProductSort>,
    /// Back office only; the storefront always lists active products
    pub status: Option<Visibility>,
}

impl FormRequest for ProductIndexQuery {
    fn prepare(&mut self) {
        trim_opt(&mut self.search);
    }
}

fn https_url(url: &str) -> Result<(), ValidationError> {
    let ok = url.starts_with("https://")
        && url.len() > "https://".len()
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '<' || c == '>');
    if ok { Ok(()) } else { Err(ValidationError::new("https_url").with_message("validation.image_url_https".into())) }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ProductRequest {
    #[validate(range(min = 1, message = "validation.category_required"))]
    pub category_id: i64,
    #[validate(length(min = 2, max = 200, message = "validation.product_name_between"))]
    pub name: String,
    #[validate(length(max = 5000, message = "validation.description_max"))]
    #[serde(default)]
    pub description: String,
    #[validate(range(min = 0, max = 100_000_000, message = "validation.price_between"))]
    pub price_cents: i64,
    #[validate(range(min = 0, max = 1_000_000, message = "validation.stock_between"))]
    pub stock: i32,
    #[validate(length(max = 2048, message = "validation.image_url_max"), custom(function = "https_url"))]
    pub image_url: Option<String>,
    #[serde(default = "default_true")]
    pub is_active: bool,
    /// Optimistic lock: the `version` the edit form was loaded at. Updates made from a stale
    /// form are refused with 409 instead of overwriting newer data (stock sold meanwhile).
    #[validate(range(min = 1, message = "validation.version_invalid"))]
    pub version: Option<i32>,
}

fn default_true() -> bool {
    true
}

impl FormRequest for ProductRequest {
    fn prepare(&mut self) {
        trim(&mut self.name);
        trim(&mut self.description);
        trim_opt(&mut self.image_url);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CategoryRequest {
    #[validate(length(min = 2, max = 100, message = "validation.category_name_between"))]
    pub name: String,
}

impl FormRequest for CategoryRequest {
    fn prepare(&mut self) {
        trim(&mut self.name);
    }
}

// ----------------------------------------------------------------------------- orders

// Serialize: validator copies the value into its error params
#[derive(Debug, Deserialize, Serialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct OrderLineRequest {
    #[validate(range(min = 1, message = "validation.product_invalid"))]
    pub product_id: i64,
    #[validate(range(min = 1, max = 100, message = "validation.quantity_between"))]
    pub quantity: i32,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateOrderRequest {
    #[validate(length(min = 1, max = 50, message = "validation.items_between"), nested)]
    pub items: Vec<OrderLineRequest>,
    #[validate(length(min = 2, max = 100, message = "validation.shipping_name_between"))]
    pub shipping_name: String,
    #[validate(length(min = 5, max = 255, message = "validation.address_between"))]
    pub shipping_address: String,
    #[validate(length(min = 2, max = 100, message = "validation.city_between"))]
    pub shipping_city: String,
    #[validate(length(min = 2, max = 20, message = "validation.postal_code_between"))]
    pub shipping_postal_code: String,
    #[validate(length(max = 500, message = "validation.notes_max"))]
    pub notes: Option<String>,
    /// Checkout currency (ISO 4217); the base currency (EUR) when omitted
    #[validate(custom(function = "currency_code"))]
    pub currency: Option<String>,
    /// The exchange rate the customer was shown (the `rate` from `/currencies`). When it no
    /// longer is the current rate, the order is refused (409 `currency.rate_changed`) rather
    /// than charged at a price the customer never saw.
    #[validate(custom(function = "decimal_rate"))]
    pub expected_rate: Option<String>,
}

impl FormRequest for CreateOrderRequest {
    fn prepare(&mut self) {
        trim_opt(&mut self.currency);
        trim_opt(&mut self.expected_rate);
        if let Some(c) = self.currency.as_mut() {
            c.make_ascii_uppercase();
        }
        trim(&mut self.shipping_name);
        trim(&mut self.shipping_address);
        trim(&mut self.shipping_city);
        trim(&mut self.shipping_postal_code);
        trim_opt(&mut self.notes);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct OrderIndexQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    pub status: Option<OrderStatus>,
    #[validate(length(max = 254, message = "validation.email_max"))]
    pub email: Option<String>,
}

impl FormRequest for OrderIndexQuery {
    fn prepare(&mut self) {
        trim_opt(&mut self.email);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateOrderStatusRequest {
    pub status: OrderStatus,
}

impl FormRequest for UpdateOrderStatusRequest {}

// --------------------------------------------------------------------------- payments

/// A payment provider's name as stored and routed (`stripe`): `[a-z][a-z0-9_]{1,31}`
pub fn is_provider_name(raw: &str) -> bool {
    (2..=32).contains(&raw.len())
        && raw.as_bytes()[0].is_ascii_lowercase()
        && raw.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn provider_name(raw: &str) -> Result<(), ValidationError> {
    if is_provider_name(raw) {
        Ok(())
    } else {
        Err(ValidationError::new("provider").with_message("validation.provider_invalid".into()))
    }
}

/// Back office payment list
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct PaymentIndexQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    pub status: Option<PaymentStatus>,
    #[validate(custom(function = "provider_name"))]
    pub provider: Option<String>,
    #[validate(range(min = 1, message = "validation.order_invalid"))]
    pub order_id: Option<i64>,
    #[validate(range(min = 1, message = "validation.user_invalid"))]
    pub user_id: Option<i64>,
    /// Only payments still owed a refund (`true`): the ones to watch
    pub refund_due: Option<bool>,
}

impl FormRequest for PaymentIndexQuery {
    fn prepare(&mut self) {
        trim_opt(&mut self.provider);
        if let Some(p) = self.provider.as_mut() {
            p.make_ascii_lowercase();
        }
    }
}

// ------------------------------------------------------------------------------ users

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UserIndexQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    #[validate(length(max = 100, message = "validation.search_max"))]
    pub search: Option<String>,
    pub role: Option<Role>,
    pub is_active: Option<bool>,
}

impl FormRequest for UserIndexQuery {
    fn prepare(&mut self) {
        trim_opt(&mut self.search);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateUserRequest {
    pub role: Option<Role>,
    pub is_active: Option<bool>,
}

impl FormRequest for UpdateUserRequest {}

// ------------------------------------------------------------------------- currencies

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateCurrencyRequest {
    pub is_active: bool,
}

impl FormRequest for UpdateCurrencyRequest {}

// ------------------------------------------------------------------------------- chat

pub const CHAT_MAX_CHARS: u64 = 500;
pub const SUPPORT_MAX_CHARS: u64 = 2000;

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ChatHistoryQuery {
    /// Messages strictly older than this id (infinite scroll upwards)
    #[validate(range(min = 1, message = "validation.cursor_invalid"))]
    pub before: Option<i64>,
    #[validate(range(min = 1, max = 100, message = "validation.limit_between"))]
    pub limit: Option<u32>,
}

impl FormRequest for ChatHistoryQuery {}

/// A global chat message (WebSocket `chat.send`)
#[derive(Debug, Deserialize, Validate)]
pub struct ChatMessageRequest {
    #[validate(length(min = 1, max = CHAT_MAX_CHARS, message = "validation.chat_body_between"))]
    pub body: String,
}

impl FormRequest for ChatMessageRequest {
    fn prepare(&mut self) {
        sanitize_text(&mut self.body);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct MuteRequest {
    #[validate(range(min = 1, message = "validation.user_invalid"))]
    pub user_id: i64,
    /// Omitted: until a moderator unmutes. At most 30 days.
    #[validate(range(min = 1, max = 43_200, message = "validation.mute_minutes_between"))]
    pub minutes: Option<u32>,
    #[validate(length(max = 200, message = "validation.reason_max"))]
    pub reason: Option<String>,
}

impl FormRequest for MuteRequest {
    fn prepare(&mut self) {
        if let Some(reason) = self.reason.as_mut() {
            sanitize_text(reason);
        }
        trim_opt(&mut self.reason);
    }
}

// ---------------------------------------------------------------------------- support

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct OpenSupportRequest {
    #[validate(range(min = 1, message = "validation.order_invalid"))]
    pub order_id: i64,
    #[validate(length(min = 1, max = 500, message = "validation.support_subject_between"))]
    pub message: String,
}

impl FormRequest for OpenSupportRequest {
    fn prepare(&mut self) {
        sanitize_text(&mut self.message);
    }
}

/// A message in a support conversation (WebSocket `support.send`)
#[derive(Debug, Deserialize, Validate)]
pub struct SupportMessageRequest {
    #[validate(range(min = 1, message = "validation.conversation_invalid"))]
    pub conversation_id: i64,
    #[validate(length(min = 1, max = SUPPORT_MAX_CHARS, message = "validation.support_body_between"))]
    pub body: String,
}

impl FormRequest for SupportMessageRequest {
    fn prepare(&mut self) {
        sanitize_text(&mut self.body);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct SupportIndexQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    /// Staff only: `queue` (waiting), `mine` (accepted by me), `all`
    pub scope: Option<SupportScope>,
    pub status: Option<ConversationStatus>,
}

impl FormRequest for SupportIndexQuery {}

// -------------------------------------------------------------------------- realtime

#[derive(Debug, Deserialize, Validate)]
pub struct WebSocketQuery {
    #[validate(length(min = 20, max = 100, message = "realtime.ticket_invalid"))]
    pub ticket: String,
    /// The SPA's current language: errors on the socket are sent in it
    #[validate(length(max = 10))]
    pub lang: Option<String>,
}

impl FormRequest for WebSocketQuery {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The SPA sends the guest's display currency at sign-up: it must be accepted and normalised,
    /// while any field the API does not know is still refused
    #[test]
    fn register_accepts_currency_and_refuses_unknown_fields() {
        let mut req: RegisterRequest = serde_json::from_str(
            r#"{"name":" Ada ","email":" Ada@Example.COM ","password":"correct horse battery","currency":" gbp "}"#,
        )
        .unwrap();
        req.prepare();
        assert!(req.validate().is_ok());
        assert_eq!(req.currency.as_deref(), Some("GBP"));
        assert_eq!(req.email, "ada@example.com");

        let without: RegisterRequest =
            serde_json::from_str(r#"{"name":"Ada","email":"a@b.co","password":"correct horse battery"}"#).unwrap();
        assert!(without.currency.is_none());

        let unknown = serde_json::from_str::<RegisterRequest>(
            r#"{"name":"Ada","email":"a@b.co","password":"correct horse battery","role":"admin"}"#,
        );
        assert!(unknown.is_err());

        let mut bad: RegisterRequest =
            serde_json::from_str(r#"{"name":"Ada","email":"a@b.co","password":"correct horse battery","currency":"EURO"}"#)
                .unwrap();
        bad.prepare();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn payment_filters_are_validated() {
        let mut q: PaymentIndexQuery =
            serde_json::from_str(r#"{"status":"requires_action","provider":" Stripe ","order_id":4,"refund_due":true}"#).unwrap();
        q.prepare();
        assert!(q.validate().is_ok());
        assert_eq!(q.provider.as_deref(), Some("stripe"));
        assert_eq!(q.status, Some(PaymentStatus::RequiresAction));

        for bad in [r#"{"provider":"str ipe"}"#, r#"{"provider":"1stripe"}"#, r#"{"order_id":0}"#, r#"{"user_id":-3}"#] {
            let mut q: PaymentIndexQuery = serde_json::from_str(bad).unwrap();
            q.prepare();
            assert!(q.validate().is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<PaymentIndexQuery>(r#"{"status":"paid"}"#).is_err());
        assert!(serde_json::from_str::<PaymentIndexQuery>(r#"{"amount":1}"#).is_err());
        assert!(is_provider_name("stripe") && is_provider_name("fake") && !is_provider_name("s") && !is_provider_name("Stripe"));
    }

    #[test]
    fn checkout_expected_rate_must_be_a_positive_decimal() {
        for ok in ["1.0825", "174.0015", "1", "0.00574"] {
            assert!(decimal_rate(ok).is_ok(), "{ok}");
        }
        for bad in ["", "abc", "1.", ".5", "-1.2", "1e3", "1,08"] {
            assert!(decimal_rate(bad).is_err(), "{bad}");
        }
    }
}
