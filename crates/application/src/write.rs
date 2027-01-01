use access::delegation::Binding;

pub struct WriteMeta {
    pub key: String,
    pub digest: Vec<u8>,
    pub source: Source,
}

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
