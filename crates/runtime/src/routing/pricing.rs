use application::catalog::Read as _;
use application::write::{AuthenticatedWrite, Failure};
use core_types::PriceId;
use gateway::{
    invoke::Route,
    pricing::{self, Basis, Candidate, Preview, PreviewError, PreviewRequest, Price},
};
use storage::{PgCatalog, PgPricing, PgTariffs};

use super::ModelRoutes;

#[derive(Clone)]
pub struct Publication {
    pub catalog: PgCatalog,
    pub models: ModelRoutes,
    pub prices: PgPricing,
}

impl Publication {
    pub async fn publish(
        &self,
        write: AuthenticatedWrite,
        price: Price,
    ) -> Result<PriceId, Failure> {
        let basis = if matches!(price.basis, Basis::Requested) {
            None
        } else {
            let group = self
                .catalog
                .groups(Some(price.group))
                .await?
                .pop()
                .ok_or(Failure::Missing)?;
            Some(
                price
                    .basis
                    .bind(
                        price.meter,
                        &group.platform,
                        &group.adapters,
                        &price.model,
                        |platform, alias| {
                            self.models
                                .model(platform, alias)
                                .map(|model| model.upstream.clone())
                        },
                    )
                    .ok_or(Failure::Denied)?,
            )
        };
        self.prices
            .add_price(write, price, basis)
            .await
            .map_err(Into::into)
    }
}

#[derive(Clone)]
pub struct Previews {
    pub catalog: PgCatalog,
    pub models: ModelRoutes,
    pub tariffs: PgTariffs,
}

impl Previews {
    pub async fn preview(&self, request: PreviewRequest) -> Result<Preview, Failure> {
        let meter = request.meter();
        let mut catalog = self
            .catalog
            .catalog_for(request.group, &request.model, request.at, meter)
            .await?;
        let (routes, rule) = self
            .models
            .resolve(&mut catalog, request.operation(), false)
            .map_err(|error| match error {
                crate::Error::Conflict => Failure::Conflict,
                _ => Failure::Denied,
            })?;
        let (time_factor, usage_only) = self.tariffs.time_price(request.group, request.at).await?;
        catalog
            .apply_margin(&time_factor)
            .map_err(|_| Failure::Denied)?;
        let channel_model = pricing::channel(&routes, catalog.candidates(), &catalog.route.model)
            .ok_or(Failure::Denied)?
            .to_owned();
        let candidates = catalog
            .candidates()
            .iter()
            .map(|&account| Candidate {
                account,
                platform: catalog
                    .provider(account)
                    .and_then(|provider| self.models.providers()?.get(provider)?.upstream())
                    .unwrap_or(catalog.route.platform.as_str())
                    .to_owned(),
                upstream: routes
                    .for_account(account)
                    .map_or(channel_model.as_str(), |route| {
                        route.model(&catalog.route.model)
                    })
                    .to_owned(),
            })
            .collect();
        let cost_factor = catalog
            .candidates()
            .first()
            .and_then(|id| catalog.costs.get(id))
            .map(ToString::to_string);
        let (price, profit) = request
            .usage
            .quote(
                meter,
                &catalog.rate,
                &time_factor.to_string(),
                cost_factor.as_deref(),
                usage_only,
            )
            .map_err(|error| match error {
                PreviewError::Unsupported => Failure::Denied,
                PreviewError::Invalid => Failure::Invalid,
            })?;
        let excluded = catalog.excluded().to_vec();
        Ok(Preview {
            basis: catalog.basis,
            revision: catalog.route.revision,
            rule,
            route: catalog.route.route_id.get(),
            pricing_source: catalog.route.price_id,
            public_model: catalog.route.model,
            channel_model,
            candidates,
            excluded,
            price,
            profit,
        })
    }
}
