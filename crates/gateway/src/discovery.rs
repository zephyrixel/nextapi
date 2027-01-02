use core_types::Amount;

pub struct Model {
    pub group_id: i64,
    pub is_fallback: bool,
    pub composite: bool,
    pub rules: Vec<pool::routes::Rule>,
    pub platforms: Vec<String>,
    pub revision: i64,
    pub model: String,
    pub billable: bool,
    pub basis_name: Option<String>,
    pub platform: String,
    pub sources: Vec<(Option<String>, Option<Amount>)>,
    pub factor: Option<Amount>,
    pub margin: i32,
}

pub struct Capability {
    pub platform: String,
    pub model: String,
    pub access_mode: &'static str,
    pub limit: u32,
    pub default_alias: bool,
    pub billable: bool,
}

impl Model {
    pub fn resolve<R: crate::invoke::Route>(
        &self,
        operation: &str,
        dedicated: bool,
        lookup: impl FnMut(&str, &str) -> Option<R>,
    ) -> Option<R> {
        let matched = pool::routes::Match::new(
            &self.rules,
            self.composite,
            &self.platforms,
            &self.platform,
            &self.model,
            operation,
        );
        matched.resolve(lookup).ok()?.into_iter().find(|route| {
            route.eligible(dedicated, &self.model, self.basis_name.as_deref())
                && self.sources.iter().any(|(provider, cost)| {
                    route.accepts(provider.as_deref())
                        && (provider.is_none()
                            || self.factor.as_ref().zip(cost.as_ref()).is_some_and(
                                |(factor, cost)| {
                                    pool::selection::profitable(cost, factor, self.margin)
                                },
                            ))
                })
        })
    }

    fn default_alias(&self) -> bool {
        self.billable && self.is_fallback
    }

    /// A missing price is visible in the capability catalog but cannot produce a default alias.
    pub fn capability(self, limit: u32, direct: bool) -> Capability {
        Capability {
            access_mode: pool::resources::access_mode(&self.platform, direct),
            default_alias: self.default_alias(),
            billable: self.billable,
            platform: self.platform,
            model: self.model,
            limit,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Format {
    Standard,
    Gemini,
    Codex,
}

pub struct Query {
    pub format: Format,
    pub name: Option<String>,
    pub dedicated: bool,
}

pub struct Entry {
    pub model: String,
    pub platform: String,
    pub methods: Vec<&'static str>,
    pub pinned: bool,
    pub default_alias: bool,
}

impl Query {
    /// Only billable, routable models can appear, including the default alias.
    /// The route lookup returns whether the selected model is pinned.
    pub fn select(
        &self,
        models: Vec<Model>,
        route: impl Fn(&Model, &str) -> Option<bool>,
    ) -> Vec<Entry> {
        let operations: &[&str] = match self.format {
            Format::Gemini => &["generateContent", "interactions"],
            _ if self.dedicated => &["messages", "generateContent"],
            Format::Codex => &["responses"],
            Format::Standard => &["chat", "responses", "messages", "embeddings", "systemone"],
        };
        let mut entries = Vec::new();
        for row in models {
            let alias = row.default_alias() && self.name.as_deref().is_none_or(|n| n == "default");
            if !row.billable || (!alias && self.name.as_ref().is_some_and(|n| *n != row.model)) {
                continue;
            }
            let mut pinned = false;
            let methods: Vec<_> = operations
                .iter()
                .copied()
                .filter(|op| {
                    if let Some(pin) = route(&row, op) {
                        pinned |= *op == "responses" && pin;
                        true
                    } else {
                        false
                    }
                })
                .collect();
            if methods.is_empty() {
                continue;
            }
            if alias {
                entries.push(Entry {
                    model: row.model.clone(),
                    platform: row.platform.clone(),
                    methods: methods.clone(),
                    pinned: false,
                    default_alias: true,
                });
                if self.name.is_some() {
                    continue;
                }
            }
            entries.push(Entry {
                model: row.model,
                platform: row.platform,
                methods,
                pinned,
                default_alias: false,
            });
        }
        if matches!(self.format, Format::Codex) && self.name.is_none() {
            entries.sort_by_key(|m| !m.pinned);
        }
        entries
    }
}
