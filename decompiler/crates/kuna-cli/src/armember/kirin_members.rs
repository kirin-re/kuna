//! (kirin) The members of an archive, named as `--member` selects them. A child
//! of `armember`, so the names are the ones its selection resolves.

use super::*;

/// One archive member.
pub struct ArchiveMember {
    /// The selector `--member` takes: `name`, or `name#K` when several members
    /// store that name.
    pub selector: String,
    pub size: u64,
    /// If true, the member's bytes are an object file a load can read.
    pub object: bool,
}

/// Lists the members of the archive at `path`, in archive order.
///
/// # Errors
///
/// Returns an error if the file is unreadable or not an archive.
pub fn list(path: &str) -> Result<Vec<ArchiveMember>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(members(path, &bytes)?
        .iter()
        .map(|m| ArchiveMember { selector: m.name.clone(), size: m.size, object: m.is_object() })
        .collect())
}
