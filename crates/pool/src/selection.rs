//! Deterministic ordering shared by the preview and the live selector.
use core_types::{AccountId, Amount};
use std::collections::BTreeMap;

/// Factors exposed by the route preview contract.
pub const PREVIEW_FACTORS: &[&str] = &["utilization", "id"];

#[derive(Clone, Copy, Debug)]
pub struct OptionState {
    pub account: AccountId,
    pub enabled: bool,
    pub ceiling: u32,
    pub in_use: u32,
    pub cost: i128,
}

pub struct Selection {
    candidates: Vec<AccountId>,
    excluded: Vec<AccountId>,
}

pub fn profitable(cost: &Amount, factor: &Amount, margin_bps: i32) -> bool {
    cost.atoms() * 10000 <= factor.atoms() * i128::from(10000 - margin_bps)
}

pub struct RankedRoutes<R> {
    routes: Vec<R>,
    ranks: BTreeMap<AccountId, usize>,
}

impl<R> RankedRoutes<R> {
    pub fn for_account(&self, account: AccountId) -> Option<&R> {
        self.ranks.get(&account).map(|&rank| &self.routes[rank])
    }

    pub fn first_route(&self) -> Option<&R> {
        self.routes.first()
    }

    pub fn has_single_route(&self) -> bool {
        self.routes.len() == 1
    }

    pub fn take_for_account(mut self, account: AccountId) -> Option<R> {
        self.ranks
            .get(&account)
            .map(|&rank| self.routes.swap_remove(rank))
    }
}

impl Selection {
    pub fn candidates(&self) -> &[AccountId] {
        &self.candidates
    }
    pub fn excluded(&self) -> &[AccountId] {
        &self.excluded
    }

    pub fn rank_routes<R>(
        &mut self,
        routes: Vec<R>,
        accepts: impl Fn(AccountId, &R) -> bool,
    ) -> RankedRoutes<R> {
        let ranks = self
            .candidates
            .iter()
            .filter_map(|&account| {
                routes
                    .iter()
                    .position(|route| accepts(account, route))
                    .map(|rank| (account, rank))
            })
            .collect();
        self.route_order(&ranks);
        RankedRoutes { routes, ranks }
    }

    /// Keep only candidates accepted by the current dispatch facts. Every
    /// rejected account is retained for diagnostics and never reinserted by a
    /// later adapter.
    pub fn retain(&mut self, mut accepted: impl FnMut(AccountId) -> bool) {
        self.candidates.retain(|&account| {
            let keep = accepted(account);
            if !keep {
                self.excluded.push(account);
            }
            keep
        });
    }

    /// Route priority precedes load and cost. Keep the existing order within each route.
    pub fn route_order(&mut self, ranks: &BTreeMap<AccountId, usize>) {
        self.retain(|account| ranks.contains_key(&account));
        self.candidates.sort_by_cached_key(|account| ranks[account]);
    }

    /// Hard continuation has exactly one possible owner. A preference may
    /// reorder eligible accounts, never insert an unavailable account.
    pub fn prefer(&mut self, account: AccountId, strict: bool) {
        if strict {
            self.retain(|id| id == account);
        } else if let Some(index) = self.candidates.iter().position(|&id| id == account) {
            self.candidates[..=index].rotate_right(1);
        }
    }

    /// Apply the single profit rule to storage-provided candidate facts.
    /// Selection owns the policy while storage remains responsible for rows.
    pub fn retain_profitable(
        &mut self,
        costs: &BTreeMap<AccountId, Amount>,
        factor: &Amount,
        margin_bps: i32,
    ) -> Result<(), AccountId> {
        let mut kept = Vec::with_capacity(self.candidates.len());
        let mut excluded = Vec::new();
        for &account in &self.candidates {
            let cost = costs.get(&account).ok_or(account)?;
            if profitable(cost, factor, margin_bps) {
                kept.push(account);
            } else {
                excluded.push(account);
            }
        }
        self.candidates = kept;
        self.excluded.extend(excluded);
        Ok(())
    }
}

pub fn select(resources: &mut [OptionState], binding: Option<AccountId>) -> Selection {
    // Load comes first. Break equal utilization by quoted cost, then by
    // stable identity. A full account can still be queued.
    resources.sort_unstable_by(|a, b| {
        (u64::from(a.in_use) * u64::from(b.ceiling.max(1)))
            .cmp(&(u64::from(b.in_use) * u64::from(a.ceiling.max(1))))
            .then(a.cost.cmp(&b.cost))
            .then(a.account.cmp(&b.account))
    });
    let mut result = Selection {
        candidates: vec![],
        excluded: vec![],
    };
    for item in resources {
        if item.enabled && item.ceiling > 0 && binding.is_none_or(|id| id == item.account) {
            result.candidates.push(item.account)
        } else {
            result.excluded.push(item.account)
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_selection_and_no_binding_fallback() {
        let make = |id, enabled| OptionState {
            account: AccountId::try_from(id).unwrap(),
            enabled,
            ceiling: 2,
            in_use: 1,
            cost: 10,
        };
        let mut accounts = [make(3, false), make(2, true), make(1, true)];
        let first = select(&mut accounts, None).candidates;
        accounts.reverse();
        assert_eq!(first, select(&mut accounts, None).candidates);
        assert_eq!(first[0].get(), 1);
        let cheaper = OptionState {
            cost: 1,
            ..make(2, true)
        };
        let mut choices = [make(1, true), cheaper];
        assert_eq!(select(&mut choices, None).candidates[0].get(), 2);
        choices[0].in_use = 2;
        assert_eq!(select(&mut choices, None).candidates[0].get(), 1);
        assert!(
            select(&mut accounts, Some(make(3, false).account))
                .candidates
                .is_empty()
        );
    }

    #[test]
    fn route_priority_preserves_intra_route_order_and_exclusions() {
        let [a, b, c, d] = [1, 2, 3, 4].map(|id| AccountId::try_from(id).unwrap());
        let mut selection = Selection {
            candidates: vec![a, d, c, b],
            excluded: vec![],
        };
        selection.route_order(&BTreeMap::from([(a, 1), (b, 0), (d, 0)]));
        assert_eq!(selection.candidates, [d, b, a]);
        assert_eq!(selection.excluded, [c]);
    }

    #[test]
    fn profit_filter_uses_the_boundary_and_requires_facts() {
        let first = AccountId::try_from(1).unwrap();
        let second = AccountId::try_from(2).unwrap();
        let currency = core_types::Currency::parse("USD").unwrap();
        let amount = |value| Amount::parse_exact(currency.clone(), value).unwrap();
        let factor = amount("1");
        let costs = BTreeMap::from([(first, amount("1")), (second, amount("1.01"))]);
        let mut selection = Selection {
            candidates: vec![first, second],
            excluded: vec![],
        };
        selection.retain_profitable(&costs, &factor, 0).unwrap();
        assert_eq!(selection.candidates, vec![first]);
        assert_eq!(selection.excluded, vec![second]);

        let missing = AccountId::try_from(3).unwrap();
        selection.candidates.push(missing);
        assert_eq!(
            selection.retain_profitable(&costs, &factor, 0),
            Err(missing)
        );
    }
}
