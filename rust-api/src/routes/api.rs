//! routes/api.php: every endpoint, its middleware and the permission that guards it.
//!
//! All under /api/v1. Groups:
//!   public          storefront + credentials (rate limited per IP / account)
//!   auth            any signed-in user (bearer token)
//!   can:<perm>      back office, gated per permission (operators / admins)

use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware::from_fn_with_state,
    routing::{delete, get, patch, post, put},
};

use crate::{
    http::{
        controllers::{admin, auth, catalog, chat, currencies, meta, oauth, orders, payments, realtime, support},
        middleware::auth::{authenticate, require_permission},
    },
    policies::Permission,
    state::AppState,
};

/// `->middleware('can:...')` for a group of routes
fn can(router: Router<AppState>, permission: Permission) -> Router<AppState> {
    router.route_layer(from_fn_with_state(permission, require_permission))
}

pub fn routes(state: AppState) -> Router<AppState> {
    let public = Router::new()
        .route("/meta", get(meta::show))
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/email/verify", post(auth::verify_email))
        .route("/auth/email/resend", post(auth::resend_verification))
        // Browser navigations of the Google sign-in flow, then the code exchange
        .route("/auth/google/redirect", get(oauth::redirect))
        .route("/auth/google/callback", get(oauth::callback))
        .route("/auth/google/exchange", post(oauth::exchange))
        .route("/categories", get(catalog::categories))
        .route("/products", get(catalog::products))
        .route("/products/{id}", get(catalog::product))
        .route("/currencies", get(currencies::index))
        // Payment provider callbacks: authenticated by the provider's signature, not a token
        .route(
            "/payments/webhooks/{provider}",
            post(payments::webhook).layer(DefaultBodyLimit::max(payments::WEBHOOK_MAX_BODY_BYTES)),
        )
        // Authenticated by its single-use ticket (browsers cannot send headers on a WebSocket)
        .route("/ws", get(realtime::connect));

    // Any authenticated user; handlers check ownership (policies)
    let account = Router::new()
        .route("/auth/me", get(auth::me))
        .route("/auth/profile", get(auth::profile))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/logout-all", post(auth::logout_all))
        .route("/auth/password", put(auth::change_password))
        .route("/auth/preferences", patch(auth::update_preferences))
        .route("/auth/google", delete(oauth::unlink))
        .route("/auth/google/link", post(oauth::link))
        .route("/orders", get(orders::index).post(orders::store))
        .route("/orders/{id}", get(orders::show))
        .route("/orders/{id}/cancel", post(orders::cancel))
        .route("/orders/{id}/payment", get(payments::show).post(payments::store))
        .route("/realtime/ticket", post(realtime::ticket))
        .route("/chat/messages", get(chat::history))
        .route("/chat/presence", get(chat::presence))
        .route("/support/conversations", get(support::index).post(support::store))
        .route("/support/conversations/{id}", get(support::show))
        .route("/support/conversations/{id}/close", post(support::close));

    let chat_moderation = can(
        Router::new().route("/chat/mutes", get(chat::mutes).post(chat::mute)).route("/chat/mutes/{id}", delete(chat::unmute)),
        Permission::ChatModerate,
    );
    let support_staff =
        can(Router::new().route("/support/conversations/{id}/accept", post(support::accept)), Permission::SupportManage);
    let currencies_admin = can(
        Router::new()
            .route("/admin/currencies", get(currencies::admin_index))
            .route("/admin/currencies/refresh", post(currencies::refresh))
            .route("/admin/currencies/sync", get(currencies::sync_status))
            .route("/admin/currencies/{code}", patch(currencies::update)),
        Permission::CurrenciesManage,
    );

    let catalog_admin = can(
        Router::new()
            .route("/admin/products", get(admin::products::index).post(admin::products::store))
            .route(
                "/admin/products/{id}",
                get(admin::products::show).put(admin::products::update).delete(admin::products::destroy),
            )
            .route("/admin/categories", get(admin::categories::index).post(admin::categories::store))
            .route("/admin/categories/{id}", put(admin::categories::update).delete(admin::categories::destroy)),
        Permission::CatalogManage,
    );

    let orders_view = can(
        Router::new().route("/admin/orders", get(admin::orders::index)).route("/admin/orders/{id}", get(admin::orders::show)),
        Permission::OrdersViewAll,
    );
    let orders_manage = can(
        Router::new()
            .route("/admin/orders/{id}/status", patch(admin::orders::update_status))
            .route("/admin/payments/{id}/sync", post(payments::admin_sync)),
        Permission::OrdersUpdateStatus,
    );
    let payments_view = can(Router::new().route("/admin/payments", get(payments::admin_index)), Permission::OrdersViewAll);

    let dashboard = can(Router::new().route("/admin/dashboard", get(admin::dashboard::stats)), Permission::DashboardView);

    let users_view = can(Router::new().route("/admin/users", get(admin::users::index)), Permission::UsersView);
    let users_manage = can(Router::new().route("/admin/users/{id}", patch(admin::users::update)), Permission::UsersManage);

    let authenticated = Router::new()
        .merge(account)
        .merge(catalog_admin)
        .merge(orders_view)
        .merge(orders_manage)
        .merge(payments_view)
        .merge(dashboard)
        .merge(users_view)
        .merge(users_manage)
        .merge(chat_moderation)
        .merge(support_staff)
        .merge(currencies_admin)
        // Outermost on this group: runs before every `can` layer above
        .route_layer(from_fn_with_state(state, authenticate));

    Router::new().merge(public).merge(authenticated)
}
