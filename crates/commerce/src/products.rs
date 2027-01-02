//! Shared product facts for publication and checkout discovery.
use crate::{PaymentRail, Publication, Quote, Tender};
use std::collections::{BTreeMap, BTreeSet};

pub struct Catalog {
    pub has_rails: bool,
    offers: Vec<Offer>,
}

pub struct Offer {
    pub method: String,
    pub price: Tender,
    quote: Quote,
}

pub struct Edit {
    pub method: String,
    pub product: String,
    pub revision: Option<i64>,
    pub title: String,
    pub bonus_minor: i64,
    pub enabled: bool,
}

impl Offer {
    fn publication<'a>(&self, publications: &'a [Publication]) -> Option<&'a Publication> {
        publications
            .iter()
            .find(|p| p.method == self.method && p.product == self.quote.product_id)
    }
}

impl Catalog {
    pub fn from_rails(rails: &[impl PaymentRail]) -> Self {
        Self {
            has_rails: !rails.is_empty(),
            offers: rails
                .iter()
                .filter(|rail| rail.instance().accepts_new)
                .map(|rail| Offer {
                    method: rail.method().into(),
                    price: rail.price().clone(),
                    quote: rail.quote(),
                })
                .collect(),
        }
    }

    pub fn publication(&self, edit: Edit) -> Option<Publication> {
        let offer = self
            .offers
            .iter()
            .find(|offer| offer.method == edit.method && offer.quote.product_id == edit.product)?;
        if !crate::order::valid_product_edit(
            &edit.title,
            offer.quote.principal_minor,
            edit.bonus_minor,
        ) {
            return None;
        }
        Some(Publication {
            method: edit.method,
            product: edit.product,
            base_revision: offer.quote.product_revision.clone(),
            revision: edit.revision.unwrap_or_default(),
            title: edit.title,
            bonus_minor: edit.bonus_minor,
            enabled: edit.enabled,
        })
    }

    /// Keep stale overrides editable, but never advertise them as enabled.
    pub fn editable(&self, publications: &[Publication]) -> Vec<Edit> {
        let mut products = BTreeMap::new();
        for offer in &self.offers {
            let quote = &offer.quote;
            let p = offer.publication(publications);
            products.insert(
                (&offer.method, &quote.product_id),
                Edit {
                    method: offer.method.clone(),
                    product: quote.product_id.clone(),
                    revision: p.map(|o| o.revision),
                    title: p.map_or_else(|| quote.title.clone(), |o| o.title.clone()),
                    bonus_minor: p.map_or(quote.bonus_minor, |o| o.bonus_minor),
                    enabled: p.is_none_or(|o| o.applies_to(&quote.product_revision)),
                },
            );
        }
        products.into_values().collect()
    }

    /// Public options use the first eligible channel in deployment order.
    pub fn published(&self, publications: &[Publication]) -> Vec<(&Offer, Quote)> {
        let mut seen = BTreeSet::new();
        self.offers
            .iter()
            .filter_map(|offer| {
                let quote = offer
                    .quote
                    .clone()
                    .published(offer.publication(publications))?;
                seen.insert((&offer.method, &offer.quote.product_id))
                    .then_some((offer, quote))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(revision: i64) -> Offer {
        Offer {
            method: "synthetic_method".into(),
            price: Tender {
                currency: core_types::Currency::parse("USD").unwrap(),
                minor_units: 100,
                scale: 2,
            },
            quote: Quote {
                product_id: "synthetic_product".into(),
                product_revision: "base".into(),
                title: "Synthetic product".into(),
                principal_minor: 100,
                bonus_minor: 5,
                rate_ppm: 1_000_000,
                fee_bps: 0,
                timeout_minutes: 30,
                instance_id: 1,
                merchant: "synthetic_merchant".into(),
                revision,
                currency: "USD".into(),
                minor: 100,
            },
        }
    }

    #[test]
    fn publication_and_discovery_share_one_catalog() {
        let catalog = Catalog {
            has_rails: true,
            offers: vec![offer(2), offer(1)],
        };
        let mut initial = catalog.editable(&[]);
        assert_eq!(initial.len(), 1);
        let mut edit = initial.pop().unwrap();
        assert_eq!(edit.revision, None);
        edit.bonus_minor = 20;
        edit.revision = Some(3);
        let mut publication = catalog.publication(edit).unwrap();
        let published = catalog.published(std::slice::from_ref(&publication));
        assert_eq!(published.len(), 1);
        let quote = &published[0].1;
        assert_eq!(quote.revision, 2);
        assert_eq!(quote.product_revision, "3:base");
        assert_eq!(quote.credit_minor(), Some(120));

        publication.base_revision = "superseded".into();
        let stale = [publication];
        assert!(catalog.published(&stale).is_empty());
        let mut edit = catalog.editable(&stale).pop().unwrap();
        assert!(!edit.enabled);
        assert_eq!(edit.revision, Some(3));
        assert_eq!(edit.bonus_minor, 20);
        edit.bonus_minor = 101;
        assert!(catalog.publication(edit).is_none());
    }
}
