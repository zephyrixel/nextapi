use chrono::Utc;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    pub as_of: String,
}

impl<T> FromIterator<T> for Page<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self {
            items: items.into_iter().collect(),
            next_cursor: None,
            as_of: Utc::now().to_rfc3339(),
        }
    }
}

impl<T> Page<T> {
    pub fn with_cursor(
        mut rows: impl Iterator<Item = T>,
        limit: usize,
        key: impl FnOnce(&T) -> String,
    ) -> Self {
        let mut page: Self = rows.by_ref().take(limit).collect();
        if rows.next().is_some() {
            page.next_cursor = page.items.last().map(key);
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentinel_does_not_become_the_cursor() {
        let page = Page::with_cursor((1..=51).rev(), 50, |id| id.to_string());
        assert_eq!(page.items.len(), 50);
        assert_eq!(page.next_cursor.as_deref(), Some("2"));
        let page = Page::with_cursor((1..=50).rev(), 50, |id| id.to_string());
        assert_eq!(page.next_cursor, None);
    }
}
