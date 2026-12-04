//! Form requests: every input the API accepts, with its validation rules.
//! Unknown JSON fields are rejected (`deny_unknown_fields`), so a client can never sneak in
//! `role` or `price` where it is not expected (mass assignment).

use serde::{Deserialize, Serialize};
use validator::{Validate, ValidationError};

use crate::{
    models::{
        order::OrderStatus,
        product::{ProductSort, Visibility},
    },
    policies::Role,
    services::passwords::{MAX_LENGTH as PW_MAX, MIN_LENGTH as PW_MIN},
    support::validation::{FormRequest, trim, trim_opt},
};

// ------------------------------------------------------------------------------- auth

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct RegisterRequest {
    #[validate(length(min = 2, max = 100, message = "The name must be between 2 and 100 characters."))]
    pub name: String,
    #[validate(
        email(message = "The email must be a valid email address."),
        length(max = 254, message = "The email may not be longer than 254 characters.")
    )]
    pub email: String,
    #[validate(length(min = PW_MIN, max = PW_MAX, message = "The password must be between 10 and 128 characters."))]
    pub password: String,
}

impl FormRequest for RegisterRequest {
    fn prepare(&mut self) {
        trim(&mut self.name);
        self.email = self.email.trim().to_lowercase();
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    #[validate(length(min = 3, max = 254, message = "The email field is required."))]
    pub email: String,
    #[validate(length(min = 1, max = PW_MAX, message = "The password field is required."))]
    pub password: String,
    /// Label for the token ("Chrome on Windows"), shown nowhere sensitive
    #[validate(length(max = 100, message = "The device name may not be longer than 100 characters."))]
    pub device_name: Option<String>,
}

impl FormRequest for LoginRequest {
    fn prepare(&mut self) {
        self.email = self.email.trim().to_lowercase();
        trim_opt(&mut self.device_name);
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ChangePasswordRequest {
    #[validate(length(min = 1, max = PW_MAX, message = "The current password field is required."))]
    pub current_password: String,
    #[validate(length(min = PW_MIN, max = PW_MAX, message = "The password must be between 10 and 128 characters."))]
    pub password: String,
}

impl FormRequest for ChangePasswordRequest {}

// ---------------------------------------------------------------------------- catalog

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ProductIndexQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    #[validate(length(max = 100, message = "The search may not be longer than 100 characters."))]
    pub search: Option<String>,
    #[validate(range(min = 1, message = "The category is invalid."))]
    pub category_id: Option<i64>,
    #[validate(range(min = 0, message = "The minimum price must be positive."))]
    pub min_price: Option<i64>,
    #[validate(range(min = 0, message = "The maximum price must be positive."))]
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
    if ok {
        Ok(())
    } else {
        Err(ValidationError::new("https_url").with_message("The image URL must be a valid https:// address.".into()))
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct ProductRequest {
    #[validate(range(min = 1, message = "The category field is required."))]
    pub category_id: i64,
    #[validate(length(min = 2, max = 200, message = "The name must be between 2 and 200 characters."))]
    pub name: String,
    #[validate(length(max = 5000, message = "The description may not be longer than 5000 characters."))]
    #[serde(default)]
    pub description: String,
    #[validate(range(min = 0, max = 100_000_000, message = "The price must be between 0 and 1,000,000.00."))]
    pub price_cents: i64,
    #[validate(range(min = 0, max = 1_000_000, message = "The stock must be between 0 and 1,000,000."))]
    pub stock: i32,
    #[validate(
        length(max = 2048, message = "The image URL may not be longer than 2048 characters."),
        custom(function = "https_url")
    )]
    pub image_url: Option<String>,
    #[serde(default = "default_true")]
    pub is_active: bool,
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
    #[validate(length(min = 2, max = 100, message = "The name must be between 2 and 100 characters."))]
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
    #[validate(range(min = 1, message = "The product is invalid."))]
    pub product_id: i64,
    #[validate(range(min = 1, max = 100, message = "The quantity must be between 1 and 100."))]
    pub quantity: i32,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateOrderRequest {
    #[validate(length(min = 1, max = 50, message = "An order must contain between 1 and 50 products."), nested)]
    pub items: Vec<OrderLineRequest>,
    #[validate(length(min = 2, max = 100, message = "The name must be between 2 and 100 characters."))]
    pub shipping_name: String,
    #[validate(length(min = 5, max = 255, message = "The address must be between 5 and 255 characters."))]
    pub shipping_address: String,
    #[validate(length(min = 2, max = 100, message = "The city must be between 2 and 100 characters."))]
    pub shipping_city: String,
    #[validate(length(min = 2, max = 20, message = "The postal code must be between 2 and 20 characters."))]
    pub shipping_postal_code: String,
    #[validate(length(max = 500, message = "The notes may not be longer than 500 characters."))]
    pub notes: Option<String>,
}

impl FormRequest for CreateOrderRequest {
    fn prepare(&mut self) {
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
    #[validate(length(max = 254, message = "The email may not be longer than 254 characters."))]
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

// ------------------------------------------------------------------------------ users

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UserIndexQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
    #[validate(length(max = 100, message = "The search may not be longer than 100 characters."))]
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
