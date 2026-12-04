//! Laravel-style length-aware pagination:
//! `{"data": [...], "meta": {"current_page", "per_page", "total", "last_page", "from", "to"}}`

use serde::{Deserialize, Serialize};

pub const DEFAULT_PER_PAGE: u32 = 24;
pub const MAX_PER_PAGE: u32 = 100;
/// Deep OFFSETs get slow on large tables; nobody pages past this in a UI (use search/filters)
pub const MAX_PAGE: u32 = 10_000;

#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub page: u32,
    pub per_page: u32,
}

impl Page {
    /// Clamps client input to sane bounds instead of rejecting it
    pub fn new(page: Option<u32>, per_page: Option<u32>) -> Self {
        Self { page: page.unwrap_or(1).clamp(1, MAX_PAGE), per_page: per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, MAX_PER_PAGE) }
    }

    pub fn limit(&self) -> i64 {
        i64::from(self.per_page)
    }

    pub fn offset(&self) -> i64 {
        i64::from(self.page - 1) * i64::from(self.per_page)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageMeta {
    pub current_page: u32,
    pub per_page: u32,
    pub total: i64,
    pub last_page: u32,
    pub from: Option<i64>,
    pub to: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Paginated<T> {
    pub data: Vec<T>,
    pub meta: PageMeta,
}

impl<T> Paginated<T> {
    pub fn new(data: Vec<T>, page: Page, total: i64) -> Self {
        let total = total.max(0);
        let per_page = i64::from(page.per_page);
        let last_page = ((total + per_page - 1) / per_page).max(1);
        let from = page.offset() + 1;
        let (from, to) = if data.is_empty() { (None, None) } else { (Some(from), Some(from + data.len() as i64 - 1)) };
        Self {
            data,
            meta: PageMeta {
                current_page: page.page,
                per_page: page.per_page,
                total,
                last_page: u32::try_from(last_page).unwrap_or(u32::MAX),
                from,
                to,
            },
        }
    }

    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Paginated<U> {
        Paginated { data: self.data.into_iter().map(f).collect(), meta: self.meta }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_input() {
        let p = Page::new(Some(0), Some(1000));
        assert_eq!((p.page, p.per_page), (1, MAX_PER_PAGE));
        assert_eq!(Page::new(Some(3), Some(10)).offset(), 20);
    }

    #[test]
    fn meta_is_length_aware() {
        let p = Paginated::new(vec![1, 2, 3], Page::new(Some(2), Some(3)), 7);
        assert_eq!(p.meta.last_page, 3);
        assert_eq!((p.meta.from, p.meta.to), (Some(4), Some(6)));
        let empty: Paginated<i32> = Paginated::new(vec![], Page::new(None, None), 0);
        assert_eq!(empty.meta.last_page, 1);
        assert_eq!(empty.meta.from, None);
    }
}
