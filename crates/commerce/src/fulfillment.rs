pub enum Voucher {
    Capacity(i32),
    Subscription { group: i64, days: i32 },
    Wallet,
}

impl Voucher {
    pub fn from_terms(
        capacity: Option<i32>,
        group: Option<i64>,
        days: Option<i32>,
    ) -> Option<Self> {
        match (capacity, group, days) {
            (Some(delta), None, None) => Some(Self::Capacity(delta)),
            (None, Some(group), Some(days)) => Some(Self::Subscription { group, days }),
            (None, None, None) => Some(Self::Wallet),
            _ => None,
        }
    }
}
