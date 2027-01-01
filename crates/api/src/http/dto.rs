use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::error::Error;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Money {
    pub amount: String,
    pub currency: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum NullableEdit<T> {
    Clear {},
    Set { value: T },
}

impl From<&core_types::Amount> for Money {
    fn from(value: &core_types::Amount) -> Self {
        Self {
            currency: value.currency().code().to_owned(),
            amount: value.to_string(),
        }
    }
}

impl TryFrom<Money> for core_types::Amount {
    type Error = Error;

    fn try_from(value: Money) -> Result<Self, Error> {
        let currency =
            core_types::Currency::parse(&value.currency).map_err(|_| Error::InvalidInput)?;
        Self::parse_exact(currency, &value.amount).map_err(|_| Error::InvalidInput)
    }
}
