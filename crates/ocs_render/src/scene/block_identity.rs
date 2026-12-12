//! ArchLine: block identity for SELECTSIMILAR.
//!
//! The reference of a dynamic block points at an evaluated anonymous copy
//! (`*U1`), a snapshot made for that one instance; the block the user means
//! is the one the copy was made from. DATAEXTRACTION's block and attribute
//! columns are upstream's since v2026.43; what stays here is how two block
//! references are told apart.

use document::entities::Insert;
use document::{Document, EntityType};

/// The name of the block `insert` stands for: its dynamic definition when it
/// refers to an evaluated copy, otherwise the block it names.
pub fn definition_name(document: &Document, insert: &Insert) -> String {
    if !insert.block_name.starts_with("*U") {
        return insert.block_name.clone();
    }
    document
        .dynamic_definition_for_insert(insert.common.handle)
        .and_then(|definition| document.block_records.iter().find(|br| br.handle == definition))
        .map(|br| br.name.clone())
        .filter(|name| !name.starts_with('*'))
        .unwrap_or_else(|| insert.block_name.clone())
}

/// What makes two block references "the same block" for SELECTSIMILAR: the
/// definition name, ignoring case; empty for anything that is not a reference.
pub fn block_identity(doc: &Document, entity: &EntityType) -> String {
    match entity {
        EntityType::Insert(insert) => definition_name(doc, insert).to_uppercase(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use crate::scene::Scene;
    use document::entities::Insert;
    use document::types::Vector3;
    use document::EntityType;

    fn add_insert(scene: &mut Scene, block: &str, x: f64) -> document::Handle {
        scene.add_entity(EntityType::Insert(Insert::new(block, Vector3::new(x, 0.0, 0.0))))
    }

    #[test]
    fn select_similar_keeps_blocks_apart() {
        let mut scene = Scene::new();
        let first = add_insert(&mut scene, "Door", 0.0);
        add_insert(&mut scene, "Door", 5.0);
        add_insert(&mut scene, "Window", 10.0);
        scene.select_entity(first, true);
        assert_eq!(scene.select_similar(130), 1);
    }
}
