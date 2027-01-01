use crate::{PaymentRail, Publication, Quote};

/// The publication console only needs offer facts. It has no rail credentials.
pub struct Product {
    pub method: String,
    pub id: String,
    pub base_revision: String,
    pub title: String,
    pub principal_minor: i64,
    pub bonus_minor: i64,
}

pub struct Edit {
    pub method: String,
    pub product: String,
    pub revision: i64,
    pub title: String,
    pub bonus_minor: i64,
    pub enabled: bool,
}

impl Product {
    pub fn from_rail(rail: &impl PaymentRail) -> Option<Self> {
        if !rail.instance().accepts_new {
            return None;
        }
        let quote = rail.quote();
        Some(Self {
            method: rail.method().into(),
            id: quote.product_id,
            base_revision: quote.product_revision,
            title: quote.title,
            principal_minor: quote.principal_minor,
            bonus_minor: quote.bonus_minor,
        })
    }

    pub fn publication(&self, edit: Edit) -> Option<Publication> {
        if !crate::order::valid_product_edit(&edit.title, self.principal_minor, edit.bonus_minor) {
            return None;
        }
        Some(Publication {
            method: edit.method,
            product: edit.product,
            base_revision: self.base_revision.clone(),
            revision: edit.revision,
            title: edit.title,
            bonus_minor: edit.bonus_minor,
            enabled: edit.enabled,
        })
    }
}

pub fn publication<'a>(
    publications: &'a [Publication],
    method: &str,
    product: &str,
) -> Option<&'a Publication> {
    publications
        .iter()
        .find(|publication| publication.method == method && publication.product == product)
}

pub struct Offer {
    pub method: String,
    pub price: crate::Tender,
    quote: Quote,
}
impl Offer {
    pub fn from_rail(rail: &impl PaymentRail) -> Option<Self> {
        rail.instance().accepts_new.then(|| Self {
            method: rail.method().into(),
            price: rail.price().clone(),
            quote: rail.quote(),
        })
    }
}

pub fn published<'a>(offers: &'a [Offer], publications: &[Publication]) -> Vec<(&'a Offer, Quote)> {
    let mut seen = std::collections::BTreeSet::new();
    offers
        .iter()
        .filter_map(|offer| {
            let quote = &offer.quote;
            let published = publication(publications, &offer.method, &quote.product_id);
            let quote = quote.clone().published(published)?;
            seen.insert((&offer.method, &offer.quote.product_id))
                .then_some((offer, quote))
        })
        .collect()
}
