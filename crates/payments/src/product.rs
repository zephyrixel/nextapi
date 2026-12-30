use super::{Config, Failure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A fixed tier. All money is in hundredths. Rates are tender units per USD,
/// scaled by one million. Apply the fee before the single upward rounding.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    pub id: String,
    pub title: String,
    pub principal_minor: i64,
    #[serde(default)]
    pub bonus_minor: i64,
    pub rate_ppm: i64,
    #[serde(default)]
    pub fee_bps: i32,
    pub timeout_minutes: i32,
}

impl Product {
    pub(super) fn validate(&self, currency: &str, price: i64) -> Result<(), Failure> {
        if !super::valid_id(&self.id)
            || self.id.len() > 64
            || self.title.trim().is_empty()
            || self.title.len() > 96
            || self.title.chars().any(char::is_control)
            || !(1..=999_999_999_999).contains(&self.principal_minor)
            || !(0..=self.principal_minor).contains(&self.bonus_minor)
            || !(1..=1_000_000_000).contains(&self.rate_ppm)
            || (currency == "USD" && self.rate_ppm != 1_000_000)
            || !(0..=10000).contains(&self.fee_bps)
            || !(1..=1440).contains(&self.timeout_minutes)
        {
            return Err(Failure::Rejected);
        }
        let numerator = i128::from(self.principal_minor)
            * i128::from(self.rate_ppm)
            * i128::from(10000 + self.fee_bps);
        if (numerator + 9_999_999_999) / 10_000_000_000 != i128::from(price) {
            return Err(Failure::Rejected);
        }
        Ok(())
    }

    pub(super) fn resolve(config: &Config) -> Result<(Self, String), Failure> {
        let Some(product) = &config.product else {
            // Original installations quoted a fixed USD 100 credit explicitly.
            return Ok((
                Self {
                    id: commerce::top_up::PRODUCT.into(),
                    title: "NextAPI".into(),
                    principal_minor: commerce::top_up::PRICE_MINOR,
                    bonus_minor: 0,
                    rate_ppm: 0,
                    fee_bps: 0,
                    timeout_minutes: 30,
                },
                config.revision.to_string(),
            ));
        };
        product.validate(&config.currency, config.price_minor)?;
        let bytes = serde_json::to_vec(&(product, &config.currency, config.price_minor))
            .map_err(|_| Failure::Rejected)?;
        Ok((product.clone(), hex::encode(Sha256::digest(bytes))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_requires_exact_tender_and_never_charges_for_bonus() {
        let mut p = Product {
            id: "small".into(),
            title: "Small".into(),
            principal_minor: 1001,
            bonus_minor: 100,
            rate_ppm: 7_200_000,
            fee_bps: 150,
            timeout_minutes: 30,
        };
        assert!(p.validate("CNY", 7316).is_ok());
        assert!(p.validate("CNY", 7315).is_err());
        assert!(p.validate("USD", 7316).is_err());
        p.rate_ppm = 0;
        assert!(p.validate("CNY", 7316).is_err());
    }
}
