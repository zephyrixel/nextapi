use super::{preflight, print_json};
use application::installation::{Candidate, Installation, ProbeError, Release};
use serde_json::{Value, json};
use std::cmp::Ordering;

pub fn release(
    version: &str,
    schema: Option<i64>,
    embedded_web: bool,
) -> Result<Release, &'static str> {
    Ok(Release {
        version: version.parse().map_err(|_| "invalid package version")?,
        schema: schema.ok_or("no migrations")?,
        embedded_web,
    })
}

fn candidate(current: &Release, candidate: Candidate) -> Value {
    let direction = match candidate.release.version.cmp_precedence(&current.version) {
        Ordering::Greater => "update",
        Ordering::Less => "rollback",
        Ordering::Equal => "same",
    };
    let ready = candidate.ready(
        current,
        candidate.preflight == preflight(Installation::Ready),
    );
    json!({
        "path": candidate.path, "direction": direction, "release": candidate.release,
        "preflight": candidate.preflight, "ready": ready,
    })
}

pub fn releases(
    current: Release,
    probes: impl Iterator<Item = Result<Candidate, ProbeError>>,
) -> Result<(), &'static str> {
    let candidates = probes
        .map(|result| {
            let probe = result.map_err(|error| match error {
                ProbeError::Missing => "missing release binary",
                ProbeError::Execute => "cannot run release",
                ProbeError::Failed => "release check failed",
                ProbeError::Metadata => "invalid release metadata",
                ProbeError::Status => "invalid release status",
            })?;
            Ok::<_, &'static str>(candidate(&current, probe))
        })
        .collect::<Result<Vec<_>, _>>()?;
    print_json(&json!({"current": current, "candidates": candidates}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_precedence_is_independent_of_deployment_readiness() {
        let current = release("1.9.0", Some(1), true).unwrap();
        let report = |version, embedded_web, status: &str| {
            candidate(
                &current,
                Candidate {
                    path: "synthetic-candidate".into(),
                    release: release(version, Some(2), embedded_web).unwrap(),
                    preflight: status.into(),
                },
            )
        };
        let update = report("1.10.0", false, "initialized");
        assert_eq!(update["direction"], "update");
        assert_eq!(update["ready"], false);
        let rollback = report("1.9.0-rc.1", true, "incompatible schema");
        assert_eq!(rollback["direction"], "rollback");
        assert_eq!(rollback["ready"], false);
        let same = report("1.9.0+build", true, "initialized");
        assert_eq!(same["direction"], "same");
        assert_eq!(same["ready"], true);
    }
}
