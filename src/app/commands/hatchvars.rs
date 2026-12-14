//! Hatch system variables. `HPGAPTOL` is the largest gap in a boundary that
//! HATCH and GRADIENT still treat as closed (BOUNDARY has its own Tolerance
//! option, the same mechanism). 0 means the objects must close exactly. The
//! drawing's header has no slot for it: upstream keeps it in the settings
//! (`prefs.hatch_gap_tolerance`) and reads it, with units and arithmetic, in
//! `sysvars.rs`, which also updates the mirror here. This file keeps only the
//! mirror, for the code with no `App` at hand (BIM, the Hatch window).

use std::cell::Cell;

/// What a boundary must close to when `HPGAPTOL` is 0.
const EXACT: f64 = 1.0e-6;

thread_local! {
    static HPGAPTOL: Cell<f64> = const { Cell::new(0.0) };
}

/// Mirror the app's persisted `hatch_gap_tolerance` (the one HATCH's `Gap`
/// option and `SETVAR` change) for the code that has no `App` at hand.
pub(crate) fn set_gap_tolerance(gap: f64) {
    HPGAPTOL.with(|c| c.set(gap));
}

/// The gap tolerance HATCH and GRADIENT build their boundaries with.
pub(crate) fn gap_tolerance() -> f64 {
    let gap = HPGAPTOL.with(Cell::get);
    if gap > 0.0 { gap } else { EXACT }
}

#[cfg(test)]
mod tests {
    use crate::app::{Message, OpenCADStudio};

    fn run(app: &mut OpenCADStudio, cmd: &str) -> String {
        let start = app.command_line.history.len();
        let _ = app.run_command_line(cmd);
        app.command_line.history[start..]
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn hatches(app: &OpenCADStudio) -> usize {
        app.tabs[0]
            .scene
            .session
            .document
            .entities()
            .filter(|e| matches!(e, document::EntityType::Hatch(_)))
            .count()
    }

    /// A 10 x 10 square whose last side stops 0.5 short of the corner.
    fn square_with_a_gap() -> OpenCADStudio {
        let mut app = OpenCADStudio::new_for_test();
        app.automation_op(r#"{"op":"new"}"#);
        for line in ["0,0 10,0", "10,0 10,10", "10,10 0,10", "0,10 0,0.5"] {
            app.automation_op(&format!(r#"{{"op":"run","cmd":"LINE {line}"}}"#));
            let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        }
        app
    }

    #[test]
    fn a_gap_in_the_boundary_stops_hatch_by_default() {
        let mut app = square_with_a_gap();
        run(&mut app, "-HATCH 5,5");
        assert_eq!(hatches(&app), 0);
    }

    #[test]
    fn hpgaptol_lets_hatch_close_a_gap_up_to_that_size() {
        let mut app = square_with_a_gap();
        run(&mut app, "HPGAPTOL 1");
        run(&mut app, "-HATCH 5,5");
        assert_eq!(hatches(&app), 1);
    }

    #[test]
    fn hpgaptol_smaller_than_the_gap_does_not_close_it() {
        let mut app = square_with_a_gap();
        run(&mut app, "HPGAPTOL 0.1");
        run(&mut app, "-HATCH 5,5");
        assert_eq!(hatches(&app), 0);
    }

    /// The HATCH window works from the same outlines, so it closes the gap too.
    #[test]
    fn the_hatch_window_honours_hpgaptol() {
        let mut app = square_with_a_gap();
        run(&mut app, "HATCH");
        assert_eq!(app.hatch_dialog.as_ref().expect("the window opens").outlines.len(), 0);
        app.hatch_dialog_cancel();
        run(&mut app, "HPGAPTOL 1");
        run(&mut app, "HATCH");
        assert_eq!(app.hatch_dialog.as_ref().expect("the window opens").outlines.len(), 1);
    }

    #[test]
    fn hpgaptol_is_read_and_set_like_a_system_variable() {
        let mut app = square_with_a_gap();
        assert!(run(&mut app, "SETVAR HPGAPTOL 0.25").contains("HPGAPTOL = 0.25"));
        assert!(run(&mut app, "HPGAPTOL 3").contains("HPGAPTOL = 3"));
        let out = run(&mut app, "HPGAPTOL -1");
        assert!(out.contains("between 0 and 5000"), "got: {out:?}");
        let out = run(&mut app, "HPGAPTOL");
        assert!(out.contains("<3>"), "a rejected value leaves it unchanged; got: {out:?}");
    }
}
