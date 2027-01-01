use super::Rejection;

pub struct Search {
    pub kind: &'static str,
    pub native: bool,
    pub quota: Option<u32>,
}

pub enum Action {
    Search {
        kind: &'static str,
        native: bool,
        connector: bool,
    },
    ModifyObject {
        reference: Option<i64>,
        version: i64,
    },
}

pub enum Registration {
    Search(Search),
    ModifyObject { id: i64, version: i64 },
    Credits,
}

pub fn before_send(
    action: Option<Action>,
    allow_credits: bool,
    quota: impl FnOnce() -> Option<u32>,
) -> Result<impl Iterator<Item = Registration>, Rejection> {
    let registration = match action {
        Some(Action::Search {
            kind,
            native,
            connector,
        }) => Some(Registration::Search(Search {
            kind,
            native,
            quota: if connector {
                Some(quota().ok_or(Rejection::Unsatisfied)?)
            } else {
                None
            },
        })),
        Some(Action::ModifyObject { reference, version }) => Some(Registration::ModifyObject {
            id: reference.ok_or(Rejection::Unsatisfied)?,
            version,
        }),
        None => None,
    };
    Ok(registration
        .into_iter()
        .chain(allow_credits.then_some(Registration::Credits)))
}
