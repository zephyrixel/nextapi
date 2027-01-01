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

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Reference {
    pub id: String,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MeterValue {
    pub dimension: String,
    pub unit: String,
    pub value: String,
}

pub fn parse_instant(value: &str) -> Result<core_types::InstantUtc, Error> {
    let time = chrono::DateTime::parse_from_rfc3339(value).map_err(|_| Error::InvalidInput)?;
    let nanos = time.timestamp_subsec_nanos();
    // RFC3339 permits more fractional digits than chrono stores.
    if nanos >= 1_000_000_000
        || value.split_once('.').is_some_and(|(_, tail)| {
            tail.bytes()
                .take_while(u8::is_ascii_digit)
                .skip(6)
                .any(|digit| digit != b'0')
        })
    {
        return Err(Error::InvalidInput);
    }
    core_types::InstantUtc::from_micros(time.timestamp_micros()).map_err(|_| Error::InvalidInput)
}

pub fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

pub fn usd_money(amount: String) -> Money {
    Money {
        amount,
        currency: "USD".into(),
    }
}

pub fn datetime(value: &str) -> Result<chrono::DateTime<chrono::Utc>, Error> {
    chrono::DateTime::from_timestamp_micros(parse_instant(value)?.as_micros())
        .ok_or(Error::InvalidInput)
}

pub fn usd_amount(money: Money) -> Result<core_types::Amount, super::error::Error> {
    if money.currency != "USD" {
        return Err(super::error::Error::InvalidInput);
    }
    ledger::charge::usd(&money.amount).map_err(|_| super::error::Error::InvalidInput)
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Tender {
    pub minor_units: String,
    pub currency: String,
    pub scale: u8,
}
