//! ArchLine: the classic menus and the Standard bar run commands that exist.
//! Most of those commands are registered by the application, above the UI
//! crate, so these checks live here.

use crate::modules::registry;
use crate::ui::classic_menu::{menus, Action, Entry, MenuDef};
use crate::ui::classic_toolbar::{items_for, ClassicItem};
use crate::ui::toolbar_layout::ToolbarId;
use crate::ui::toolbar_registry::entries;
use std::collections::HashSet;

fn leaves<'a>(entries: &'a [Entry], out: &mut Vec<&'a Action>) {
    for e in entries {
        match e {
            Entry::Item { action, .. } => out.push(action),
            Entry::Sub { entries, .. } => leaves(entries, out),
            Entry::Sep | Entry::Tabs => {}
        }
    }
}

fn commands(menu: &MenuDef) -> Vec<String> {
    let mut actions = Vec::new();
    leaves(&menu.entries, &mut actions);
    actions
        .into_iter()
        .filter_map(|a| match a {
            Action::Cmd(c) => Some(c.clone()),
            Action::Msg(_) => None,
        })
        .collect()
}

/// First word of a command line, upper case: `ZOOM WINDOW` → `ZOOM`.
fn head(command: &str) -> String {
    command
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_uppercase()
}

/// The sources of the command dispatcher, where a command line such as
/// `ZOOM PREVIOUS` is matched as one quoted literal.
const DISPATCHER: &str = concat!(
    include_str!("../app/commands/mod.rs"),
    include_str!("../app/commands/fileops.rs"),
    include_str!("../app/commands/display.rs"),
    include_str!("../app/commands/blocks.rs"),
    include_str!("../app/commands/view.rs"),
    include_str!("../app/commands/styleprops.rs"),
    include_str!("../app/commands/draw.rs"),
    include_str!("../app/commands/dim.rs"),
    include_str!("../app/commands/inquiry.rs"),
    include_str!("../app/commands/layers.rs"),
    include_str!("../app/commands/layerprops.rs"),
);

#[test]
fn every_command_exists() {
    let registered: HashSet<String> = crate::command::all_registered_command_names()
        .into_iter()
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let ribbon = registry::ribbon_commands();
    let ribbon_heads: HashSet<String> = ribbon.keys().map(|k| head(k)).collect();
    let mut missing = Vec::new();
    for m in menus() {
        for c in commands(m) {
            let upper = c.to_ascii_uppercase();
            let known = if c.split_whitespace().count() > 1 {
                // A first word alone proves little (`ZOOM WINDWO` would
                // pass): the whole line must come from the ribbon or be a
                // literal the dispatcher matches.
                ribbon.contains_key(&upper) || DISPATCHER.contains(&format!("\"{upper}\""))
            } else {
                ribbon.contains_key(&upper)
                    || registered.contains(&head(&c))
                    || ribbon_heads.contains(&head(&c))
            };
            if !known {
                missing.push(format!("{}: {c}", m.title));
            }
        }
    }
    assert!(missing.is_empty(), "commands with no source: {missing:#?}");
}

fn bar_named(name: &str) -> ToolbarId {
    entries()
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no bar named {name}"))
}

/// Commands a bar can run: main buttons and variants.
fn bar_commands(id: ToolbarId) -> Vec<String> {
    let mut v = Vec::new();
    for i in items_for(id) {
        if let ClassicItem::Button(b) = i {
            if b.variants.is_empty() {
                v.push(b.main.id.to_string());
            } else {
                v.extend(b.variants.iter().map(|t| t.id.to_string()));
            }
        }
    }
    v
}

#[test]
fn the_standard_bar_replaces_file_and_runs_registered_commands() {
    assert!(entries().iter().all(|(_, n)| *n != "File"), "File is now Standard");
    let registered = crate::command::all_registered_command_names();
    let cmds = bar_commands(bar_named("Standard"));
    for c in ["NEW", "OPEN", "SAVE", "SAVEAS", "PLOT", "UNDO", "REDO", "PAN", "HELP", "CLOSE", "QUIT"] {
        assert!(cmds.iter().any(|x| x == c), "Standard lacks {c}");
    }
    for c in &cmds {
        let base = c.split(' ').next().unwrap();
        assert!(
            registered.contains(&c.as_str()) || registered.contains(&base),
            "{c} is not a registered command"
        );
    }
}
