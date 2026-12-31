//! Deterministic ordering shared by the preview and the live selector.
use core_types::{AccountId, Amount};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct OptionState {
    pub account: AccountId,
    pub enabled: bool,
    pub ceiling: u32,
    pub in_use: u32,
    pub cost: i128,
}

pub struct Selection {
    pub candidates: Vec<AccountId>,
    pub excluded: Vec<AccountId>,
}

pub fn profitable(cost: &Amount, factor: &Amount, margin_bps: i32) -> bool {
    cost.atoms() * 10000 <= factor.atoms() * i128::from(10000 - margin_bps)
}

impl Selection {
    /// Keep only candidates accepted by the current dispatch facts. Every
    /// rejected account is retained for diagnostics and never reinserted by a
    /// later adapter.
    pub fn retain(&mut self, mut accepted: impl FnMut(AccountId) -> bool) {
        let mut kept = Vec::with_capacity(self.candidates.len());
        for account in self.candidates.drain(..) {
            if accepted(account) {
                kept.push(account);
            } else {
                self.excluded.push(account);
            }
        }
        self.candidates = kept;
    }

    /// Hard continuation has exactly one possible owner. A preference may
    /// reorder eligible accounts, never insert an unavailable account.
    pub fn prefer(&mut self, account: AccountId, strict: bool) {
        if strict {
            self.candidates.retain(|&id| {
                if id != account {
                    self.excluded.push(id);
                    false
                } else {
                    true
                }
            });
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
    fn filtering_keeps_order_and_records_exclusions() {
        let mut selection = Selection {
            candidates: vec![
                AccountId::try_from(1).unwrap(),
                AccountId::try_from(2).unwrap(),
            ],
            excluded: vec![],
        };
        selection.retain(|account| account.get() == 2);
        assert_eq!(selection.candidates[0].get(), 2);
        assert_eq!(selection.excluded[0].get(), 1);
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
