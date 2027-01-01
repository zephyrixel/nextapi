//! Compare only trusted binaries explicitly supplied by the release operator.
//! A candidate must run its own preflight against the deployment's database.
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, path::Path, process::Command};

#[derive(Serialize, Deserialize)]
pub struct Release {
    version: Version,
    schema: i64,
    embedded_web: bool,
}

impl Release {
    pub fn new(version: &str, schema: i64, embedded_web: bool) -> Result<Self, &'static str> {
        Ok(Self {
            version: version.parse().map_err(|_| "invalid package version")?,
            schema,
            embedded_web,
        })
    }

    fn direction(&self, candidate: &Self) -> &'static str {
        match candidate.version.cmp_precedence(&self.version) {
            Ordering::Greater => "update",
            Ordering::Less => "rollback",
            Ordering::Equal => "same",
        }
    }
}

fn read(binary: &Path, command: &str) -> Result<Vec<u8>, &'static str> {
    let output = Command::new(binary)
        .arg(command)
        .output()
        .map_err(|_| "cannot run release")?;
    if !output.status.success() {
        return Err("release check failed");
    }
    Ok(output.stdout)
}

pub fn check(current: Release, paths: Vec<String>) -> Result<serde_json::Value, &'static str> {
    if paths.is_empty() {
        return Err("expected at least one trusted release binary");
    }
    let mut candidates = Vec::new();
    for path in paths {
        let binary = Path::new(&path)
            .canonicalize()
            .map_err(|_| "missing release binary")?;
        let release: Release = serde_json::from_slice(&read(&binary, "version")?)
            .map_err(|_| "invalid release metadata")?;
        let status = read(&binary, "preflight")?;
        let preflight = std::str::from_utf8(&status)
            .map_err(|_| "invalid release status")?
            .trim();
        let ready = preflight == "initialized" && (!current.embedded_web || release.embedded_web);
        candidates.push(serde_json::json!({
            "path": path, "direction": current.direction(&release), "release": release,
            "preflight": preflight, "ready": ready,
        }));
    }
    Ok(serde_json::json!({"current": current, "candidates": candidates}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_order_uses_semver_precedence() {
        let release = |v: &str| Release {
            version: v.parse().unwrap(),
            schema: 1,
            embedded_web: true,
        };
        let current = release("1.9.0");
        assert_eq!(current.direction(&release("1.10.0")), "update");
        assert_eq!(current.direction(&release("1.9.0-rc.1")), "rollback");
        assert_eq!(current.direction(&release("1.9.0+build")), "same");
    }
}
