use crate::{Entitlements, Funding, Subject, WindowRef};
use core_types::{Amount, CallId, InstantUtc, ItemId};

pub struct Demand {
    pub funding: Funding,
    pub required: Amount,
    pub already_held: Amount,
    pub windows: Vec<WindowRef>,
}

pub struct HoldLine {
    pub window: WindowRef,
    pub delta: Amount,
}

pub struct HoldPlan {
    pub funding: Funding,
    pub additional: Amount,
    pub lines: Vec<HoldLine>,
}

pub enum HoldState {
    Reserved,
    Settled,
    Released,
    UnderReview,
}

pub struct Hold {
    pub call: CallId,
    pub item: Option<ItemId>,
    pub state: HoldState,
    pub plan: HoldPlan,
    pub review_at: InstantUtc,
    pub generation: u64,
}

pub enum Limit {
    InsufficientFunds,
    WindowExhausted(WindowRef),
    Expired,
    InvalidAmount,
    MissingEntitlement,
}

pub(crate) fn additional(required: &Amount, held: &Amount) -> Result<Amount, Limit> {
    if required.atoms() < 0 || held.atoms() < 0 {
        return Err(Limit::InvalidAmount);
    }
    let delta = required
        .checked_sub(held)
        .map_err(|_| Limit::InvalidAmount)?;
    Amount::from_atoms(delta.currency().clone(), delta.atoms().max(0))
        .map_err(|_| Limit::InvalidAmount)
}

pub fn reserve(snapshot: &Entitlements, demand: Demand) -> Result<HoldPlan, Limit> {
    let additional = additional(&demand.required, &demand.already_held)?;
    let check = |balance: &Amount, held: &Amount| -> Result<bool, Limit> {
        let left = balance
            .checked_sub(held)
            .and_then(|v| v.checked_sub(&additional))
            .map_err(|_| Limit::InvalidAmount)?;
        Ok(left.atoms() >= 0)
    };
    match &demand.funding {
        Funding::Wallet(owner) => {
            let w = snapshot
                .wallet
                .as_ref()
                .filter(|w| w.owner == *owner)
                .ok_or(Limit::MissingEntitlement)?;
            if !check(&w.balance, &w.held)? {
                return Err(Limit::InsufficientFunds);
            }
        }
        Funding::Subscription { root, user, group } => {
            let sub = snapshot
                .subscription
                .as_ref()
                .filter(|s| s.root == *root && s.user == *user && s.group == *group)
                .ok_or(Limit::MissingEntitlement)?;
            if !sub.valid.contains(snapshot.at) {
                return Err(Limit::Expired);
            }
            if !demand.windows.iter().any(|r| {
                r.subject == Subject::Subscription(*root) && r.generation == sub.generation
            }) {
                return Err(Limit::MissingEntitlement);
            }
        }
        // Meter-only calls still occupy the configured quota windows. They
        // simply have no wallet or subscription source to debit.
        Funding::MeterOnly => {}
    }
    let mut lines = Vec::new();
    for reference in demand.windows {
        if lines.iter().any(|line: &HoldLine| line.window == reference) {
            return Err(Limit::InvalidAmount);
        }
        let window = snapshot
            .windows
            .iter()
            .find(|w| w.reference == reference)
            .ok_or(Limit::MissingEntitlement)?;
        if !window.valid.contains(snapshot.at) {
            return Err(Limit::Expired);
        }
        let remaining = window
            .limit
            .checked_sub(&window.used)
            .map_err(|_| Limit::InvalidAmount)?;
        if !check(&remaining, &window.held)? {
            return Err(Limit::WindowExhausted(reference));
        }
        lines.push(HoldLine {
            window: reference,
            delta: additional.clone(),
        });
    }
    Ok(HoldPlan {
        funding: demand.funding,
        additional,
        lines,
    })
}
