#[derive(Clone)]
pub struct Binding {
    pub delegation: i64,
    pub session: Vec<u8>,
    pub tool: &'static str,
    pub access: Vec<u8>,
}

pub fn admin_tool(tool: &str) -> bool {
    tool.starts_with("admin_")
}

pub const MCP_LIMIT: i64 = 300;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub name: &'static str,
    pub write: bool,
}

impl Scope {
    pub fn available(self, admin: bool) -> bool {
        admin || !admin_tool(self.name)
    }

    pub fn allowed(self, admin: bool, granted: &[String]) -> bool {
        self.available(admin) && granted.iter().any(|name| name == self.name)
    }

    fn sensitive(self) -> bool {
        self.write || admin_tool(self.name)
    }
}

pub struct Consent(Vec<Scope>);

#[derive(Debug, PartialEq, Eq)]
pub enum Review {
    Declined,
    Confirm,
    Grant,
}

impl Consent {
    /// Omitted scopes default to personal reads, even for an administrator.
    pub fn request(
        catalog: impl ExactSizeIterator<Item = Scope>,
        admin: bool,
        requested: Option<&[&str]>,
    ) -> Result<Self, crate::Denial> {
        if requested.is_some_and(|names| names.is_empty() || names.len() > catalog.len()) {
            return Err(crate::Denial::OutsideScope);
        }
        let scopes: Vec<_> = catalog
            .filter(|scope| {
                scope.available(admin)
                    && match requested {
                        Some(names) => names.contains(&scope.name),
                        None => !scope.sensitive(),
                    }
            })
            .collect();
        // Each catalog entry occurs once. Missing, repeated or disallowed names
        // all leave fewer entries than were requested.
        if requested.is_some_and(|names| scopes.len() != names.len()) {
            return Err(crate::Denial::OutsideScope);
        }
        Ok(Self(scopes))
    }

    pub fn contains(&self, scope: Scope) -> bool {
        self.0.contains(&scope)
    }

    pub fn review(&self, approved: &[String]) -> Result<Review, crate::Denial> {
        if approved.is_empty() {
            return Ok(Review::Declined);
        }
        if approved.len() > self.0.len() {
            return Err(crate::Denial::OutsideScope);
        }
        let mut count = 0;
        let mut confirm = false;
        for scope in &self.0 {
            if approved.iter().any(|name| name == scope.name) {
                count += 1;
                confirm |= scope.sensitive();
            }
        }
        if count != approved.len() {
            return Err(crate::Denial::OutsideScope);
        }
        Ok(if confirm {
            Review::Confirm
        } else {
            Review::Grant
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: Scope = Scope {
        name: "synthetic_read",
        write: false,
    };
    const WRITE: Scope = Scope {
        name: "synthetic_write",
        write: true,
    };
    const ADMIN: Scope = Scope {
        name: "admin_synthetic_read",
        write: false,
    };
    const CATALOG: [Scope; 3] = [READ, WRITE, ADMIN];

    #[test]
    fn default_consent_never_includes_sensitive_tools() {
        for admin in [false, true] {
            let consent = Consent::request(CATALOG.into_iter(), admin, None).unwrap();
            assert!(consent.contains(READ));
            for scope in [WRITE, ADMIN] {
                assert!(!consent.contains(scope));
                assert!(consent.review(&[scope.name.into()]).is_err());
            }
        }
    }

    #[test]
    fn explicit_scopes_require_a_unique_authorized_subset() {
        for invalid in [
            vec![],
            vec![ADMIN.name],
            vec!["missing"],
            vec![READ.name, READ.name],
        ] {
            assert!(Consent::request(CATALOG.into_iter(), false, Some(&invalid)).is_err());
        }
        let consent =
            Consent::request(CATALOG.into_iter(), true, Some(&CATALOG.map(|s| s.name))).unwrap();
        assert_eq!(consent.review(&[]).unwrap(), Review::Declined);
        assert_eq!(consent.review(&[READ.name.into()]).unwrap(), Review::Grant);
        for scope in [WRITE, ADMIN] {
            let approved = [scope.name.into(), READ.name.into()];
            assert_eq!(consent.review(&approved).unwrap(), Review::Confirm);
            assert!(
                consent
                    .review(&[scope.name.into(), scope.name.into()])
                    .is_err()
            );
        }
    }
}
