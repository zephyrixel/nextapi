pub enum IdError {
    NonPositive,
}

macro_rules! define_ids {
    ($($name:ident),+ $(,)?) => {$(
        /// A positive, database-assigned identifier.
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(i64);

        impl TryFrom<i64> for $name {
            type Error = IdError;

            fn try_from(_value: i64) -> Result<Self, Self::Error> {
                todo!()
            }
        }

        impl $name {
            pub fn get(self) -> i64 { todo!() }
        }
    )+};
}

define_ids!(
    UserId,
    GrantId,
    GroupId,
    AccountId,
    CapacityId,
    CallId,
    AttemptId,
    SessionId,
    JobId,
    ItemId,
    OrderId,
    RefundId,
    SettlementId,
);
