//! Authorization: roles grant permissions (RBAC). The backend is the only authority; the
//! frontend receives the caller's permission list from `/auth/me` and uses it for UX only
//! (hiding buttons / routes), never as a security boundary.

use serde::{Deserialize, Serialize};

use crate::{
    http::middleware::auth::AuthUser,
    support::errors::{AppError, AppResult},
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
            Role::User => &[OrdersCreate, OrdersViewOwn],
            Role::Operator => &[OrdersCreate, OrdersViewOwn, CatalogManage, OrdersViewAll, OrdersUpdateStatus, DashboardView],
            Role::Admin => &[
                OrdersCreate,
                OrdersViewOwn,
                CatalogManage,
                OrdersViewAll,
                OrdersUpdateStatus,
                DashboardView,
                UsersView,
                UsersManage,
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

    #[test]
    fn permission_names() {
        assert_eq!(serde_json::to_string(&Permission::CatalogManage).unwrap(), "\"catalog.manage\"");
    }
}
