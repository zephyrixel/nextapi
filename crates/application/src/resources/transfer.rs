use super::{Deserialize, Failure, Serialize, Time};
use pool::resources::{self, proxies};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportAccount {
    pub source: String,
    pub external_id: String,
    pub name: String,
    pub platform: String,
    pub capacity: i32,
    pub cost_multiplier: String,
    pub groups: Vec<String>,
    pub proxy: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportProxy {
    pub name: String,
    pub transport: String,
    pub fallback: Option<String>,
    pub expires_at: Option<Time>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub accounts: Vec<ImportAccount>,
    pub proxies: Vec<ImportProxy>,
}
#[derive(Serialize)]
pub struct Preview {
    pub preview_id: String,
    pub changes: BTreeMap<String, String>,
}

impl Transfer {
    /// Resolve references within this import first. Only pre-existing routes need I/O.
    pub fn plan<'a>(
        &'a self,
        supports: impl Fn(&str) -> bool,
        groups_for: impl Fn(&str, Option<&str>) -> Result<&'a [i64], Failure>,
    ) -> Result<Vec<(&'a str, Vec<i64>)>, Failure> {
        if !(1..=500).contains(&(self.accounts.len() + self.proxies.len())) {
            return Err(Failure::Invalid);
        }
        let mut proxies = BTreeMap::new();
        for p in &self.proxies {
            let allowed = groups_for(&p.transport, p.fallback.as_deref())?;
            if !proxies::valid_name(&p.name) || proxies.insert(&p.name, allowed).is_some() {
                return Err(Failure::Invalid);
            }
        }
        let mut names = BTreeSet::new();
        let mut sources = BTreeSet::new();
        let mut existing = Vec::new();
        for a in &self.accounts {
            if !resources::identifier(&a.source)
                || !resources::identifier(&a.external_id)
                || !sources.insert((&a.source, &a.external_id))
                || a.name.trim().is_empty()
                || a.name.len() > 128
                || !names.insert(&a.name)
                || !supports(&a.platform)
                || !(0..=10000).contains(&a.capacity)
                || !resources::valid_batch_size(a.groups.len())
            {
                return Err(Failure::Invalid);
            }
            crate::catalog::multiplier(&a.cost_multiplier)?;
            let groups = a
                .groups
                .iter()
                .map(|s| super::positive(s))
                .collect::<Result<Vec<_>, _>>()?;
            if groups.iter().collect::<BTreeSet<_>>().len() != groups.len() {
                return Err(Failure::Invalid);
            }
            if let Some(proxy) = &a.proxy {
                if let Some(allowed) = proxies.get(proxy) {
                    if !resources::covers_groups(allowed, &groups) {
                        return Err(Failure::Forbidden);
                    }
                } else {
                    existing.push((proxy.as_str(), groups));
                }
            }
        }
        Ok(existing)
    }
}
