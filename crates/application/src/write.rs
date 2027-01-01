use access::delegation::Binding;

#[derive(Clone)]
pub struct WriteMeta {
    pub key: String,
    pub digest: Vec<u8>,
    pub source: Source,
}

#[derive(Clone)]
pub enum Source {
    Console,
    Delegated(Box<Binding>),
    Invocation {
        grant: i64,
        group: i64,
        dedicated: bool,
    },
}

impl WriteMeta {
    pub fn console(key: String, digest: Vec<u8>) -> Self {
        Self {
            key,
            digest,
            source: Source::Console,
        }
    }

    pub fn delegated(self, binding: Binding) -> Self {
        Self {
            key: format!("mcp/{}/{}/{}", binding.delegation, binding.tool, self.key),
            source: Source::Delegated(Box::new(binding)),
            ..self
        }
    }
}

/// Authenticated write input for operations whose action is selected by the caller.
#[derive(Clone)]
pub struct WriteIntent {
    pub actor: i64,
    pub revision: i64,
    pub meta: WriteMeta,
    pub action: &'static str,
    pub target: Option<i64>,
}

impl WriteIntent {
    pub fn console(
        actor: &access::Actor,
        meta: WriteMeta,
        action: &'static str,
        target: Option<i64>,
    ) -> Self {
        Self {
            actor: actor.id,
            revision: actor.revision,
            meta,
            action,
            target,
        }
    }

    pub fn fingerprint(&self) -> &[u8] {
        &self.meta.digest
    }
}

pub enum Failure {
    Invalid,
    Authentication,
    Forbidden,
    Missing,
    Conflict,
    Stale,
    Denied,
    Rate,
    CommitUnknown,
    Unavailable,
}
