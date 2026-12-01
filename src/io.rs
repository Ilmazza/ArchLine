//! Application-level drawing loads, including ArchLine metadata migration.

pub use ocs_io::io::*;

pub fn load_bytes_finalized(
    path: &std::path::Path,
    bytes: Vec<u8>,
) -> Result<document::Document, String> {
    let mut doc = ocs_io::io::load_bytes_finalized(path, bytes)?;
    crate::bim::migrate::migrate_document(&mut doc);
    Ok(doc)
}

pub fn finalize_loaded_outcome(
    path: &std::path::Path,
    outcome: document::ReadOutcome,
) -> Result<document::ReadOutcome, String> {
    ocs_io::io::finalize_loaded_outcome(path, outcome).map(migrate)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_file_for_open(
    path: &std::path::Path,
    progress: Option<std::sync::Arc<dyn Fn(u16) + Send + Sync>>,
    attempt: &OpenAttempt,
    low_memory_viewing: bool,
) -> Result<document::ReadOutcome, OpenAttemptFailure> {
    ocs_io::io::load_file_for_open(path, progress, attempt, low_memory_viewing).map(migrate)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_file(path: &std::path::Path) -> Result<document::Document, String> {
    let mut doc = ocs_io::io::load_file(path)?;
    crate::bim::migrate::migrate_document(&mut doc);
    Ok(doc)
}

fn migrate(mut outcome: document::ReadOutcome) -> document::ReadOutcome {
    crate::bim::migrate::migrate_document(&mut outcome.document);
    outcome
}
