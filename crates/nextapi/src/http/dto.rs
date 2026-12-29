//! Control-plane DTOs. IDs, exact decimal amounts and instants cross the boundary as strings.
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// An omitted patch field means unchanged. Only an explicit clear operation
// can remove a nullable value.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Money {
    pub amount: String,
    pub currency: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Tender {
    pub minor_units: String,
    pub currency: String,
    pub scale: u8,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    pub as_of: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct FieldError {
    pub field: String,
    pub row_id: Option<String>,
    pub code: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidInput,
    Unauthenticated,
    Forbidden,
    NotFound,
    Conflict,
    RevisionMismatch,
    Unsatisfied,
    PreconditionRequired,
    RateLimited,
    Capacity,
    Upstream,
    Unavailable,
    Timeout,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    pub request_id: String,
    pub field_errors: Option<Vec<FieldError>>,
    pub retry_after_ms: Option<u32>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ErrorEnvelope {
    pub error: ApiError,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Reference {
    pub id: String,
    pub revision: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OperationView {
    pub id: String,
    pub operation: String,
    pub status: String,
    pub resource: Option<Reference>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum NullableEdit<T> {
    Clear {},
    Set { value: T },
}

// Keep the JSON parser and OpenAPI schema in agreement for all patch fields.
macro_rules! patch {
    ($name:ident { $($field:ident: $ty:ty),+ $(,)? }) => {
        #[derive(Serialize, Deserialize, ToSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $(
                #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
                #[schema(nullable = false)]
                pub $field: Option<$ty>,
            )+
        }
    };
}

mod catalog;
mod commerce;
mod identity;
mod pricing;
mod settings;
mod usage;

pub use catalog::*;
pub use commerce::*;
pub use identity::*;
pub use pricing::*;
pub use settings::*;
pub use usage::*;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn actions_use_the_route_vocabulary() {
        let action = Action::from(access::Action::RequestRefund);
        assert_eq!(to_value(action).unwrap(), json!("request_refund"));
        assert!(from_value::<Action>(json!("requestRefund")).is_err());
        assert!(from_value::<Action>(json!("unknown")).is_err());
    }

    #[test]
    fn patch_preserves_omission_clear_and_explicit_values() {
        for input in [
            json!({}),
            json!({"enabled": false, "cost_multiplier": "0"}),
            json!({"proxy_id": {"mode": "clear"}}),
            json!({"proxy_id": {"mode": "set", "value": "9007199254740993"}}),
        ] {
            let patch = from_value::<AccountPatch>(input.clone()).unwrap();
            assert_eq!(to_value(patch).unwrap(), input);
        }
    }

    #[test]
    fn patch_rejects_ambiguous_or_read_only_fields() {
        for input in [
            json!({"enabled": null}),
            json!({"proxy_id": null}),
            json!({"proxy_id": {"mode": "set"}}),
            json!({"proxy_id": {"mode": "clear", "value": "1"}}),
            json!({"configured": true}),
        ] {
            assert!(from_value::<AccountPatch>(input).is_err());
        }
        assert!(from_value::<KeyPatch>(json!({"quota": null})).is_err());
        assert!(
            from_value::<SettingsPatch>(json!({
                "fields": [{"name": "mail", "configured": true}]
            }))
            .is_err()
        );
    }

    #[test]
    fn missing_usage_and_zero_are_distinct() {
        for amount in [json!(null), json!("0.00000000")] {
            let input = json!({
                "id": "9007199254740993", "model": "test", "delivery": "ended",
                "billing_status": if amount.is_null() { "review" } else { "settled" },
                "units": if amount.is_null() { json!(null) } else { json!([]) },
                "amount": amount, "currency": "USD", "created_at": "2026-01-01T00:00:00Z"
            });
            let row = from_value::<CallView>(input.clone()).unwrap();
            assert_eq!(to_value(row).unwrap(), input);
        }
    }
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
    type Error = ErrorCode;

    fn try_from(value: Money) -> Result<Self, ErrorCode> {
        let currency =
            core_types::Currency::parse(&value.currency).map_err(|_| ErrorCode::InvalidInput)?;
        Self::parse_exact(currency, &value.amount).map_err(|_| ErrorCode::InvalidInput)
    }
}

pub fn parse_instant(value: &str) -> Result<core_types::InstantUtc, ErrorCode> {
    let time = chrono::DateTime::parse_from_rfc3339(value).map_err(|_| ErrorCode::InvalidInput)?;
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
        return Err(ErrorCode::InvalidInput);
    }
    core_types::InstantUtc::from_micros(time.timestamp_micros())
        .map_err(|_| ErrorCode::InvalidInput)
}

#[cfg(test)]
mod value_tests {
    use super::*;
    use core_types::{Amount, Currency};

    #[test]
    fn decimal_strings_round_trip_through_json() {
        for atoms in [0, -1, 1, 10i128.pow(28) - 1, 1 - 10i128.pow(28)] {
            let original = Amount::from_atoms(Currency::parse("USD").unwrap(), atoms).unwrap();
            let json = serde_json::to_value(Money::from(&original)).unwrap();
            assert!(json["amount"].is_string());
            let dto: Money = serde_json::from_value(json).unwrap();
            assert_eq!(Amount::try_from(dto).ok(), Some(original));
        }
    }

    #[test]
    fn timestamps_keep_the_supplied_instant() {
        let at = parse_instant("2026-01-01T00:00:00.123456Z").ok().unwrap();
        assert_eq!(
            Some(at),
            parse_instant("2026-01-01T08:00:00.1234560+08:00").ok()
        );
        for invalid in [
            "2026-02-30T00:00:00Z",
            "2026-01-01T00:00:00.1234560001Z",
            "2026-01-01T00:00:00.0000001Z",
        ] {
            assert!(parse_instant(invalid).is_err());
        }
    }
}
