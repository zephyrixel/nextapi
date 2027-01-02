use super::{Invoke, Rejection};
use crate::{
    chat::{Invocation, Plan},
    meter,
};
use core_types::{AccountId, Amount, CallId, GroupId};
use inference::chat::Chat;
use pool::selection::Selection;
use std::collections::BTreeMap;

pub struct Input<'a> {
    pub operation: &'static str,
    pub model: &'a str,
    pub stream: bool,
    pub chat: Option<&'a Chat>,
}

pub struct Binding {
    pub call: CallId,
    pub account: AccountId,
    pub generation: i64,
    pub upstream: String,
}

pub trait Route: Send + Sync {
    fn platform(&self) -> Option<&str>;
    fn eligible(&self, dedicated: bool, alias: &str, basis: Option<&str>) -> bool {
        pool::routes::grant_supports(dedicated, self.platform())
            && crate::pricing::matches_basis(basis, self.model(alias))
    }
    fn limit(&self) -> u32;
    fn accepts(&self, provider: Option<&str>) -> bool;
    fn model<'a>(&'a self, alias: &'a str) -> &'a str;
}

/// Protocol and persistence adapters keep their native request and directory types.
pub trait Planner: Send + Sync {
    type Route: Route;
    type Target;
    type Error: From<Rejection> + Send;

    fn input(&self) -> Input<'_>;
    fn declared(
        &self,
        group: GroupId,
        model: &str,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    fn object(
        &mut self,
        invocation: &Invocation,
    ) -> impl Future<Output = Result<Option<Binding>, Self::Error>> + Send;
    fn catalog(
        &self,
        group: GroupId,
        model: &str,
        meter: ledger::MeterSpec,
    ) -> impl Future<Output = Result<Catalog, Self::Error>> + Send;
    fn resolve(
        &self,
        catalog: &mut Catalog,
        operation: &str,
        dedicated: bool,
    ) -> Result<pool::selection::RankedRoutes<Self::Route>, Self::Error>;
    fn selection_context(
        &self,
        model: &str,
        invocation: &Invocation,
        previous: Option<CallId>,
        affinity: Option<&[u8]>,
    ) -> impl Future<Output = Result<SelectionContext, Self::Error>> + Send;
    fn restore(
        &mut self,
        invocation: &Invocation,
        call: CallId,
        model: &str,
        upstream: &str,
    ) -> impl Future<Output = Result<&Chat, Self::Error>> + Send;
    fn prepare(
        &self,
        catalog: &Catalog,
        route: &Self::Route,
    ) -> Result<(Self::Target, u32), Self::Error>;
}

pub enum Targets<T> {
    Single(T),
    Pool(BTreeMap<AccountId, T>),
}

impl<T> Targets<T> {
    pub fn for_account(&self, account: AccountId) -> Result<&T, Rejection> {
        match self {
            Self::Single(target) => Ok(target),
            Self::Pool(entries) => entries.get(&account).ok_or(Rejection::Unsatisfied),
        }
    }
}

pub(super) struct Selected<R> {
    pub(super) catalog: Catalog,
    routes: pool::selection::RankedRoutes<R>,
    first: AccountId,
    object: Option<Binding>,
    history: Option<CallId>,
}

impl Invoke {
    /// A fallback is one hop, only for an undeclared model and a fresh conversation.
    pub async fn fallback<P: Planner, E>(
        &mut self,
        request: &P,
        authenticate: impl Future<Output = Result<Invocation, E>>,
    ) -> Result<(), E>
    where
        E: From<P::Error>,
    {
        let input = request.input();
        if input.chat.is_none_or(|chat| chat.native.previous.is_some())
            || self.previous.is_some()
            || self.affinity.is_some()
        {
            return Err(P::Error::from(Rejection::InvalidInput).into());
        }
        if !request.declared(self.invocation.group, input.model).await? {
            let alternate = authenticate.await?;
            if alternate.user != self.invocation.user || alternate.group == self.invocation.group {
                return Err(P::Error::from(Rejection::Forbidden).into());
            }
            self.invocation = alternate;
        }
        Ok(())
    }

    pub(super) async fn candidates<P: Planner>(
        &self,
        request: &mut P,
    ) -> Result<Selected<P::Route>, P::Error> {
        let object = request.object(&self.invocation).await?;
        let input = request.input();
        let operation =
            meter::CallOperation::named(input.operation).ok_or(Rejection::Unsatisfied)?;
        let mut catalog = request
            .catalog(self.invocation.group, input.model, meter::spec(operation))
            .await?;
        let routes = request.resolve(&mut catalog, input.operation, self.invocation.dedicated)?;
        let history = input
            .chat
            .and_then(|chat| chat.native.previous)
            .map(CallId::try_from)
            .transpose()
            .map_err(|_| Rejection::InvalidInput)?;
        if let (Some(previous), Some(call)) = (self.previous, history)
            && previous != call
        {
            return Err(Rejection::InvalidInput.into());
        }
        let pinned = history.or(self.previous);
        let context = request
            .selection_context(
                &catalog.route.model,
                &self.invocation,
                pinned,
                self.affinity.as_deref(),
            )
            .await?;
        catalog.personalize(context, pinned.is_some())?;
        if let Some(binding) = &object {
            if pinned.is_some_and(|id| id != binding.call) {
                return Err(Rejection::Unsatisfied.into());
            }
            catalog.pin(binding.account, binding.generation)?;
        }
        let first = *catalog.candidates().first().ok_or(Rejection::Unsatisfied)?;
        Ok(Selected {
            catalog,
            routes,
            first,
            object,
            history,
        })
    }

    pub(super) async fn restore<P: Planner>(
        &self,
        request: &mut P,
        selected: &Selected<P::Route>,
    ) -> Result<(), P::Error> {
        let model = &selected.catalog.route.model;
        let upstream = selected
            .routes
            .for_account(selected.first)
            .ok_or(Rejection::Unsatisfied)?
            .model(model);
        if selected
            .object
            .as_ref()
            .is_some_and(|o| o.upstream != upstream)
        {
            return Err(Rejection::Unsatisfied.into());
        }
        if let Some(chat) = request.input().chat
            && chat.native.retain
            && (chat.stream || !chat.tools.is_empty())
        {
            return Err(Rejection::InvalidInput.into());
        }
        if let Some(call) = selected.history {
            let chat = request
                .restore(&self.invocation, call, model, upstream)
                .await?;
            if chat.native.prefix.is_empty()
                || (!chat.native.compact && chat.native.prefix.len() + chat.messages.len() > 128)
            {
                return Err(Rejection::InvalidInput.into());
            }
        }
        Ok(())
    }

    /// Counting uses the same primary route and history, without acquiring a permit.
    pub async fn count_plan<P: Planner>(
        self,
        request: &mut P,
    ) -> Result<(Plan, P::Route), P::Error> {
        let selected = self.candidates(request).await?;
        self.restore(request, &selected).await?;
        let route = selected
            .routes
            .take_for_account(selected.first)
            .ok_or(Rejection::Unsatisfied)?;
        let plan = selected
            .catalog
            .into_plan(self.invocation, false, route.limit(), None)?;
        Ok((plan, route))
    }
}

pub(super) fn prepare<P: Planner>(
    request: &P,
    selected: &Selected<P::Route>,
) -> Result<(Targets<P::Target>, u32), P::Error> {
    let Selected {
        catalog,
        routes,
        first,
        ..
    } = selected;
    if routes.has_single_route() {
        let (target, bound) = request.prepare(
            catalog,
            routes.for_account(*first).ok_or(Rejection::Unsatisfied)?,
        )?;
        return Ok((Targets::Single(target), bound));
    }
    // Freeze every eligible request before reserving the largest applicable bound.
    let mut entries = BTreeMap::new();
    let mut limit = 0;
    for &account in catalog.candidates() {
        let route = routes.for_account(account).ok_or(Rejection::Unsatisfied)?;
        let (target, bound) = request.prepare(catalog, route)?;
        entries.insert(account, target);
        limit = limit.max(bound);
    }
    Ok((Targets::Pool(entries), limit))
}

pub struct SelectionContext {
    pub factor: Amount,
    pub account: Option<AccountId>,
}

pub struct Catalog {
    pub display_upstream: bool,
    pub composite: bool,
    pub rules: Vec<pool::routes::Rule>,
    pub platforms: Vec<String>,
    pub group: GroupId,
    pub basis_name: Option<String>,
    pub basis: String,
    pub costs: std::collections::BTreeMap<AccountId, Amount>,
    pub margin: i32,
    pub authorizations: std::collections::BTreeMap<AccountId, (String, i64)>,
    pub route: crate::chat::Route,
    pub rate: ledger::Rate,
    pub selection: Selection,
}

impl Catalog {
    pub fn into_plan(
        self,
        invocation: Invocation,
        stream: bool,
        bound: u32,
        turn_digest: Option<Vec<u8>>,
    ) -> Result<Plan, Rejection> {
        if invocation.group != self.group {
            return Err(Rejection::Unsatisfied);
        }
        Plan::new(
            invocation,
            self.route,
            stream,
            bound,
            turn_digest,
            self.selection,
            self.authorizations
                .into_iter()
                .map(|(a, (_, generation))| (a, generation))
                .collect(),
        )
        .ok_or(Rejection::Unsatisfied)
    }

    pub fn apply_margin(&mut self, factor: &Amount) -> Result<(), Rejection> {
        self.selection
            .retain_profitable(&self.costs, factor, self.margin)
            .map_err(|_| Rejection::Unsatisfied)
    }

    pub fn provider(&self, id: AccountId) -> Option<&str> {
        self.authorizations.get(&id).map(|(p, _)| p.as_str())
    }
    pub fn candidates(&self) -> &[AccountId] {
        self.selection.candidates()
    }
    pub fn excluded(&self) -> &[AccountId] {
        self.selection.excluded()
    }
    pub fn require_account(&mut self, account: AccountId) {
        self.selection.prefer(account, true);
    }

    /// Adaptation supplies the lookup. The frozen pricing basis and grant
    /// constrain the same routes for preview, discovery and execution.
    pub fn resolve_routes<R: Route>(
        &mut self,
        operation: &str,
        dedicated: bool,
        lookup: impl FnMut(&str, &str) -> Option<R>,
    ) -> Result<
        (pool::selection::RankedRoutes<R>, Option<pool::routes::Rule>),
        pool::routes::RouteLookupError,
    > {
        let matched = pool::routes::Match::new(
            &self.rules,
            self.composite,
            &self.platforms,
            self.route.platform.as_str(),
            &self.route.model,
            operation,
        );
        let mut routes = matched.resolve(lookup)?;
        routes.retain(|r| r.eligible(dedicated, &self.route.model, self.basis_name.as_deref()));
        if routes.is_empty() {
            return Err(pool::routes::RouteLookupError::Unavailable);
        }
        let providers = &self.authorizations;
        let ranked = self.selection.rank_routes(routes, |account, route| {
            route.accepts(
                providers
                    .get(&account)
                    .map(|(provider, _)| provider.as_str()),
            )
        });
        Ok((ranked, matched.rule.cloned()))
    }

    pub fn require_model_provider(
        &mut self,
        provider: &str,
        upstream: &str,
    ) -> Result<(), Rejection> {
        if !crate::pricing::matches_basis(self.basis_name.as_deref(), upstream) {
            return Err(Rejection::Unsatisfied);
        }
        self.require_provider(provider);
        Ok(())
    }

    pub fn require_provider(&mut self, provider: &str) {
        self.selection.retain(|account| {
            self.authorizations
                .get(&account)
                .is_some_and(|(name, _)| name == provider)
        });
    }
    pub fn personalize(
        &mut self,
        context: SelectionContext,
        pinned: bool,
    ) -> Result<(), Rejection> {
        self.apply_margin(&context.factor)?;
        if let Some(account) = context.account {
            self.selection.prefer(account, pinned);
        } else if pinned {
            return Err(Rejection::Unsatisfied);
        }
        Ok(())
    }

    pub(super) fn pin(&mut self, id: AccountId, generation: i64) -> Result<(), Rejection> {
        if !self
            .authorizations
            .get(&id)
            .is_some_and(|(_, version)| *version == generation)
            || !self.selection.candidates().contains(&id)
        {
            return Err(Rejection::Unsatisfied);
        }
        self.selection.prefer(id, true);
        Ok(())
    }
}
