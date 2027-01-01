use super::{Invoke, Rejection};
use crate::{
    chat::{Invocation, Plan},
    meter,
};
use core_types::{AccountId, CallId, GroupId};
use inference::chat::Chat;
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

pub trait Catalog: Send + Sync {
    type Error;
    fn model(&self) -> &str;
    fn candidates(&self) -> &[AccountId];
    fn provider(&self, account: AccountId) -> Option<&str>;
    fn pin(&mut self, account: AccountId, generation: i64) -> Result<(), Self::Error>;
    fn into_plan(
        self,
        invocation: Invocation,
        stream: bool,
        bound: u32,
        turn: Option<Vec<u8>>,
    ) -> Result<Plan, Self::Error>;
}

pub trait Route: Send + Sync {
    fn limit(&self) -> u32;
    fn accepts(&self, provider: Option<&str>) -> bool;
    fn model<'a>(&'a self, alias: &'a str) -> &'a str;
}

/// Protocol and persistence adapters keep their native request and directory types.
pub trait Planner: Send + Sync {
    type Catalog: Catalog;
    type Route: Route;
    type Target;
    type Error: From<Rejection> + From<<Self::Catalog as Catalog>::Error> + Send;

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
    ) -> impl Future<Output = Result<Self::Catalog, Self::Error>> + Send;
    fn resolve(
        &self,
        catalog: &mut Self::Catalog,
        operation: &str,
        dedicated: bool,
    ) -> Result<Vec<Self::Route>, Self::Error>;
    fn personalize(
        &self,
        catalog: &mut Self::Catalog,
        invocation: &Invocation,
        previous: Option<CallId>,
        affinity: Option<&[u8]>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn restore(
        &mut self,
        invocation: &Invocation,
        call: CallId,
        model: &str,
        upstream: &str,
    ) -> impl Future<Output = Result<&Chat, Self::Error>> + Send;
    fn prepare(
        &self,
        catalog: &Self::Catalog,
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

pub(super) struct Selected<C, R> {
    pub(super) catalog: C,
    routes: Vec<R>,
    first: usize,
    object: Option<Binding>,
    history: Option<CallId>,
}

fn route_index(
    catalog: &impl Catalog,
    routes: &[impl Route],
    account: AccountId,
) -> Result<usize, Rejection> {
    let provider = catalog.provider(account);
    routes
        .iter()
        .position(|r| r.accepts(provider))
        .ok_or(Rejection::Unsatisfied)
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
    ) -> Result<Selected<P::Catalog, P::Route>, P::Error> {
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
        request
            .personalize(
                &mut catalog,
                &self.invocation,
                pinned,
                self.affinity.as_deref(),
            )
            .await?;
        if let Some(binding) = &object {
            if pinned.is_some_and(|id| id != binding.call) {
                return Err(Rejection::Unsatisfied.into());
            }
            catalog.pin(binding.account, binding.generation)?;
        }
        let first = *catalog.candidates().first().ok_or(Rejection::Unsatisfied)?;
        let index = route_index(&catalog, &routes, first)?;
        Ok(Selected {
            catalog,
            routes,
            first: index,
            object,
            history,
        })
    }

    pub(super) async fn restore<P: Planner>(
        &self,
        request: &mut P,
        selected: &Selected<P::Catalog, P::Route>,
    ) -> Result<(), P::Error> {
        let model = selected.catalog.model();
        let upstream = selected.routes[selected.first].model(model);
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
        let mut selected = self.candidates(request).await?;
        self.restore(request, &selected).await?;
        let route = selected.routes.swap_remove(selected.first);
        let plan = selected
            .catalog
            .into_plan(self.invocation, false, route.limit(), None)?;
        Ok((plan, route))
    }
}

pub(super) fn prepare<P: Planner>(
    request: &P,
    selected: &Selected<P::Catalog, P::Route>,
) -> Result<(Targets<P::Target>, u32), P::Error> {
    let Selected {
        catalog,
        routes,
        first,
        ..
    } = selected;
    if routes.len() == 1 {
        let (target, bound) = request.prepare(catalog, &routes[*first])?;
        return Ok((Targets::Single(target), bound));
    }
    // Freeze every eligible request before reserving the largest applicable bound.
    let mut entries = BTreeMap::new();
    let mut limit = 0;
    for &account in catalog.candidates() {
        let route = &routes[route_index(catalog, routes, account)?];
        let (target, bound) = request.prepare(catalog, route)?;
        entries.insert(account, target);
        limit = limit.max(bound);
    }
    Ok((Targets::Pool(entries), limit))
}
