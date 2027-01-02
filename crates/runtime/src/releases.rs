//! Run only trusted binaries explicitly supplied by the operator. Each candidate
//! checks its own schema against the deployment without applying migrations.
use application::installation::{Candidate, ProbeError};
use std::{path::Path, process::Command};

fn read(binary: &Path, command: &str) -> Result<Vec<u8>, ProbeError> {
    let output = Command::new(binary)
        .arg(command)
        .output()
        .map_err(|_| ProbeError::Execute)?;
    if !output.status.success() {
        return Err(ProbeError::Failed);
    }
    Ok(output.stdout)
}

pub fn check(path: String) -> Result<Candidate, ProbeError> {
    let binary = Path::new(&path)
        .canonicalize()
        .map_err(|_| ProbeError::Missing)?;
    let release =
        serde_json::from_slice(&read(&binary, "version")?).map_err(|_| ProbeError::Metadata)?;
    let status = read(&binary, "preflight")?;
    let preflight = std::str::from_utf8(&status)
        .map_err(|_| ProbeError::Status)?
        .trim()
        .to_owned();
    Ok(Candidate {
        path,
        release,
        preflight,
    })
}
