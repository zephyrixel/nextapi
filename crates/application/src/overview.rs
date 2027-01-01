use core_types::UserId;

#[derive(Clone, Copy)]
pub enum UsageScope {
    Member(UserId),
    Operations,
}

impl UsageScope {
    pub fn member(self) -> Option<UserId> {
        match self {
            Self::Member(user) => Some(user),
            Self::Operations => None,
        }
    }
}

pub struct Workspace<M, Q, U> {
    pub groups: M,
    pub platform_quotas: Q,
    pub usage: U,
}

pub struct Operations<U, A, C> {
    pub usage: U,
    pub accounts: A,
    pub cashflow: C,
}

pub const USER_PAGE_LENGTH: usize = 50;

pub fn user_page<T>(mut rows: Vec<T>, id: impl Fn(&T) -> i64) -> (Vec<T>, Option<i64>) {
    let has_more = rows.len() > USER_PAGE_LENGTH;
    rows.truncate(USER_PAGE_LENGTH);
    let next = if has_more { rows.last().map(id) } else { None };
    (rows, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentinel_does_not_become_the_cursor() {
        let (visible, cursor) = user_page((1..=51).rev().collect(), |id| *id);
        assert_eq!(visible.len(), USER_PAGE_LENGTH);
        assert_eq!(cursor, Some(2));
        let (_, cursor) = user_page((1..=50).rev().collect(), |id| *id);
        assert_eq!(cursor, None);
    }
}
