//! ArchLine: what the application adds to the lower crates' own work.
//!
//! The BIM module (`src/bim/`) lives in the application crate, above the
//! crates that read drawings (`ocs_io`), copy entities (`ocs_render`'s scene)
//! and paste them (`ocs_session`). Those crates call the hooks here; the
//! application installs them at start-up (`bim::install_hooks`). Until it
//! does, the hooks do nothing, so the lower crates and their own tests work
//! as upstream's.

use std::sync::OnceLock;

use document::{Document, Handle};

/// Called on every drawing just read, before anyone sees it.
pub type LoadedHook = fn(&mut Document);
/// Called after entities were copied or pasted, with the new handles in the
/// order of the sources (a null handle where a source was not copied).
pub type CopiedHook = fn(&mut Document, &[Handle]);

static LOADED: OnceLock<LoadedHook> = OnceLock::new();
static COPIED: OnceLock<CopiedHook> = OnceLock::new();

/// Install the application's hooks. Only the first call counts: the hooks are
/// the same functions for the life of the process.
pub fn install(loaded: LoadedHook, copied: CopiedHook) {
    let _ = LOADED.set(loaded);
    let _ = COPIED.set(copied);
}

/// A drawing was read (`ocs_io::io::finalize_loaded_outcome`,
/// `load_bytes_finalized`).
pub fn document_loaded(doc: &mut Document) {
    if let Some(hook) = LOADED.get() {
        hook(doc);
    }
}

/// Entities were copied (`Scene::copy_entities`) or pasted.
pub fn entities_copied(doc: &mut Document, copies: &[Handle]) {
    if let Some(hook) = COPIED.get() {
        hook(doc, copies);
    }
}
