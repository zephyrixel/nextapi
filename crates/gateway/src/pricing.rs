use crate::invoke::Route;
use chrono::{DateTime, Utc};
use core_types::{AccountId, Amount, GroupId, PriceId};
use inference::{CallOperation, chat::ServiceTier};
use ledger::{MeterSpec, Rate, Usage};
use pool::{routes::Rule, selection::RankedRoutes};

#[derive(Clone, Copy)]
pub enum Basis {
    Requested,
    Channel,
    Upstream,
    Response,
}

impl Basis {
    pub fn name(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Channel => "channel",
            Self::Upstream => "upstream",
            Self::Response => "response",
        }
    }

    pub fn bind(
        self,
        meter: MeterSpec,
        platform: &str,
        adapters: &[(String, String)],
        alias: &str,
        lookup: impl FnOnce(&str, &str) -> Option<String>,
    ) -> Option<String> {
        let adapter = pool::routes::model_platform(platform, adapters, alias);
        let upstream = lookup(adapter, alias)?;
        if matches!(self, Self::Response)
            && (meter != MeterSpec::TOKENS || !matches!(platform, "openai" | "claude"))
        {
            return None;
        }
        Some(upstream)
    }
}

pub fn matches_basis(bound: Option<&str>, upstream: &str) -> bool {
    bound.is_none_or(|name| name == upstream)
}

pub fn discoverable(
    route: &impl Route,
    alias: &str,
    basis: Option<&str>,
    factor: Option<&Amount>,
    margin: i32,
    sources: &[(Option<String>, Option<Amount>)],
) -> bool {
    matches_basis(basis, route.model(alias))
        && sources.iter().any(|(provider, cost)| {
            route.accepts(provider.as_deref())
                && (provider.is_none()
                    || factor.is_some_and(|factor| {
                        cost.as_ref()
                            .is_some_and(|cost| pool::selection::profitable(cost, factor, margin))
                    }))
        })
}

pub struct Price {
    pub basis: Basis,
    pub group: GroupId,
    pub model: String,
    pub rate: Rate,
    pub source: String,
    pub meter: MeterSpec,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

pub struct PreviewRequest {
    pub group: GroupId,
    pub model: String,
    pub operation: (&'static str, CallOperation),
    pub at: Option<DateTime<Utc>>,
    pub usage: PreviewUsage,
}

impl PreviewRequest {
    pub fn operation(&self) -> &'static str {
        self.operation.0
    }

    pub fn meter(&self) -> MeterSpec {
        crate::meter::spec(self.operation.1)
    }
}

pub struct Candidate {
    pub account: AccountId,
    pub platform: String,
    pub upstream: String,
}

pub struct Preview {
    pub basis: String,
    pub revision: i64,
    pub rule: Option<Rule>,
    pub route: i64,
    pub pricing_source: PriceId,
    pub public_model: String,
    pub channel_model: String,
    pub candidates: Vec<Candidate>,
    pub excluded: Vec<AccountId>,
    pub price: Option<Amount>,
    pub profit: Option<Amount>,
}

/// The same ranked route determines the public model and the cost quote.
pub fn channel<'a, R: Route>(
    routes: &'a RankedRoutes<R>,
    candidates: &[AccountId],
    model: &'a str,
) -> Option<&'a str> {
    let route = candidates
        .first()
        .and_then(|id| routes.for_account(*id))
        .or_else(|| routes.first_route())?;
    Some(route.model(model))
}

/// Measurements decoded by the entry point. Invalid numbers remain attached
/// to their measurement kind until routing and rate compatibility are known.
pub enum Measurements {
    Omitted,
    Total(Option<u32>),
    Split(Option<u32>, Option<u32>),
    Unsupported,
}

pub struct PreviewUsage {
    pub measurements: Measurements,
    pub tier: Result<Option<ServiceTier>, ()>,
    pub cached_input: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PreviewError {
    Unsupported,
    Invalid,
}

impl PreviewUsage {
    pub fn quote(
        self,
        meter: MeterSpec,
        rate: &Rate,
        time_factor: &str,
        cost_factor: Option<&str>,
        usage_only: bool,
    ) -> Result<(Option<Amount>, Option<Amount>), PreviewError> {
        let usage = self.resolve(meter, rate)?;
        ledger::pricing::preview(rate, usage, time_factor, cost_factor, usage_only)
            .map_err(|_| PreviewError::Invalid)
    }

    fn resolve(self, meter: MeterSpec, rate: &Rate) -> Result<Option<Usage>, PreviewError> {
        use Measurements::*;
        use PreviewError::{Invalid, Unsupported};

        let scalar = meter != MeterSpec::TOKENS;
        if self.tier != Ok(None) && (scalar || matches!(self.measurements, Omitted)) {
            return Err(Unsupported);
        }
        let tier = self.tier.map_err(|_| Invalid)?;
        if self.cached_input.is_some() && !matches!(self.measurements, Split(..)) {
            return Err(Unsupported);
        }
        let (total, input) = match self.measurements {
            Omitted => return Ok(None),
            Total(units) if scalar || rate.output_unit.is_none() => (units.ok_or(Invalid)?, None),
            Split(input, output) if !scalar => {
                let input = input.ok_or(Invalid)?;
                (
                    input.checked_add(output.ok_or(Invalid)?).ok_or(Invalid)?,
                    Some(input),
                )
            }
            _ => return Err(Unsupported),
        };
        let usage = crate::meter::usage(crate::chat::Usage {
            tier,
            total,
            input,
            cached_input: self.cached_input,
            cache_written: None,
        });
        meter.validate(&usage).map_err(|_| Invalid)?;
        Ok(Some(usage))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Measurements::{Omitted, Split, Total};

    #[test]
    fn preview_preserves_split_rate_errors_and_meter_only_zero() {
        let rate = Rate {
            unit: "1".into(),
            output_unit: Some("2".into()),
            cached_unit: None,
            flex_multiplier: None,
            denominator: 1,
            factors: vec![],
            steps: vec![],
        };
        let quote = |measurements, usage_only| {
            PreviewUsage {
                measurements,
                tier: Ok(None),
                cached_input: None,
            }
            .quote(MeterSpec::TOKENS, &rate, "1", Some("0.5"), usage_only)
        };
        assert_eq!(quote(Total(None), false), Err(PreviewError::Unsupported));
        assert_eq!(
            quote(Split(Some(2), None), false),
            Err(PreviewError::Invalid)
        );
        assert_eq!(quote(Omitted, false), Ok((None, None)));
        let (price, profit) = quote(Split(Some(2), Some(1)), false).unwrap();
        assert_eq!(price, Some(ledger::charge::usd("4").unwrap()));
        assert_eq!(profit, Some(ledger::charge::usd("2").unwrap()));
        let (price, _) = quote(Omitted, true).unwrap();
        assert_eq!(price, Some(ledger::charge::usd("0").unwrap()));
    }
}
