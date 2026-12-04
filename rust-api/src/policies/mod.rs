//! Authorization: roles grant permissions (RBAC). The backend is the only authority; the
//! frontend receives the caller's permission list from `/auth/me` and uses it for UX only
//! (hiding buttons / routes), never as a security boundary.

use serde::{Deserialize, Serialize};

use crate::{
    http::middleware::auth::AuthUser,
    support::{
        errors::{AppError, AppResult},
        i18n::Msg,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Operator,
    Admin,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::User, Role::Operator, Role::Admin];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Operator => "operator",
            Role::Admin => "admin",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == raw)
    }

    pub fn permissions(self) -> &'static [Permission] {
        use Permission::*;
        match self {
            Role::User => &[OrdersCreate, OrdersViewOwn, ChatPost, SupportCreate],
            Role::Operator => &[
                OrdersCreate,
                OrdersViewOwn,
                ChatPost,
                SupportCreate,
                CatalogManage,
                OrdersViewAll,
                OrdersUpdateStatus,
                DashboardView,
                SupportManage,
                ChatModerate,
            ],
            Role::Admin => &[
                OrdersCreate,
                OrdersViewOwn,
                ChatPost,
                SupportCreate,
                CatalogManage,
                OrdersViewAll,
                OrdersUpdateStatus,
                DashboardView,
                SupportManage,
                ChatModerate,
                UsersView,
                UsersManage,
                CurrenciesManage,
            ],
        }
    }

    pub fn can(self, permission: Permission) -> bool {
        self.permissions().contains(&permission)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Permission {
    #[serde(rename = "orders.create")]
    OrdersCreate,
    #[serde(rename = "orders.view_own")]
    OrdersViewOwn,
    #[serde(rename = "orders.view_all")]
    OrdersViewAll,
    #[serde(rename = "orders.update_status")]
    OrdersUpdateStatus,
    #[serde(rename = "catalog.manage")]
    CatalogManage,
    #[serde(rename = "dashboard.view")]
    DashboardView,
    #[serde(rename = "users.view")]
    UsersView,
    #[serde(rename = "users.manage")]
    UsersManage,
    #[serde(rename = "chat.post")]
    ChatPost,
    #[serde(rename = "chat.moderate")]
    ChatModerate,
    #[serde(rename = "support.create")]
    SupportCreate,
    #[serde(rename = "support.manage")]
    SupportManage,
    #[serde(rename = "currencies.manage")]
    CurrenciesManage,
}

/// Chat moderation (mute / unmute). Operators moderate customers; administrators moderate
/// everyone except other administrators. Nobody moderates themselves.
pub fn can_moderate(actor: &AuthUser, target_id: i64, target_role: Role) -> AppResult<()> {
    let allowed = actor.id != target_id
        && match actor.role {
            Role::Admin => target_role != Role::Admin,
            Role::Operator => target_role == Role::User,
            Role::User => false,
        };
    if allowed { Ok(()) } else { Err(AppError::Forbidden(Msg::new("chat.cannot_moderate"))) }
}

/// Order policy (Laravel's OrderPolicy::view): owners see their orders, staff see all
pub fn can_view_order(user: &AuthUser, order_user_id: i64) -> AppResult<()> {
    if order_user_id == user.id || user.role.can(Permission::OrdersViewAll) {
        Ok(())
    } else {
        // 404, not 403: never confirm that someone else's order id exists
        Err(AppError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_matrix() {
        assert!(!Role::User.can(Permission::CatalogManage));
        assert!(Role::Operator.can(Permission::CatalogManage));
        assert!(!Role::Operator.can(Permission::UsersManage));
        assert!(Role::Admin.can(Permission::UsersManage));
        for role in Role::ALL {
            assert!(role.can(Permission::OrdersCreate));
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
        assert_eq!(Role::parse("root"), None);
    }

    fn user(id: i64, role: Role) -> AuthUser {
        AuthUser { id, name: "x".into(), email: "x@shop.test".into(), role, token_id: 1, expires_at: chrono::Utc::now() }
    }

    #[test]
    fn moderation_matrix() {
        let admin = user(1, Role::Admin);
        let operator = user(2, Role::Operator);
        let customer = user(3, Role::User);
        // operators: customers only
        assert!(can_moderate(&operator, 3, Role::User).is_ok());
        assert!(can_moderate(&operator, 4, Role::Operator).is_err());
        assert!(can_moderate(&operator, 1, Role::Admin).is_err());
        // admins: everyone except admins
        assert!(can_moderate(&admin, 3, Role::User).is_ok());
        assert!(can_moderate(&admin, 2, Role::Operator).is_ok());
        assert!(can_moderate(&admin, 9, Role::Admin).is_err());
        // never yourself, never as a customer
        assert!(can_moderate(&admin, 1, Role::Admin).is_err());
        assert!(can_moderate(&operator, 2, Role::Operator).is_err());
        assert!(can_moderate(&customer, 5, Role::User).is_err());
        // the permission mirrors who can moderate at all
        assert!(!Role::User.can(Permission::ChatModerate));
        assert!(Role::Operator.can(Permission::ChatModerate) && Role::Admin.can(Permission::ChatModerate));
        assert!(Role::Admin.can(Permission::CurrenciesManage) && !Role::Operator.can(Permission::CurrenciesManage));
    }

    #[test]
    fn permission_names() {
        assert_eq!(serde_json::to_string(&Permission::CatalogManage).unwrap(), "\"catalog.manage\"");
    }
}
