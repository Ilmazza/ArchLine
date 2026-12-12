//! The HATCH window's gradient side on the app: resolving "Use Current",
//! the colour picks, the keys with an overlay open. (Tests below also cover
//! the Properties panel's gradient colours.)

use document::types::{Color, Transparency};
use iced::Task;

use crate::app::{ColorPickTarget, Message, ModalKind, OpenCADStudio};
use crate::modules::draw::draw::hatch_settings::HatchColor;
use crate::ui::window::hatch_dialog::HatchColorSlot;

impl OpenCADStudio {
    /// "Select Color..." in a colour list of the window: close the list and
    /// open the colour window for `slot`, showing the slot's colour. For the
    /// fill colour on "Use Current" that is the owner drawing's current
    /// colour, as everywhere in the window (not the ribbon's, which follows
    /// the selection).
    #[inline(never)]
    pub(in crate::app) fn hatch_dialog_select_color(
        &mut self,
        slot: HatchColorSlot,
    ) -> Task<Message> {
        // Only from the visible window, never over the palette or a hidden step.
        if self.hatch_palette_open() || self.active_modal != Some(ModalKind::Hatch) {
            return Task::none();
        }
        let Some(state) = self.hatch_dialog.as_mut() else {
            return Task::none();
        };
        state.color_list = None;
        let owner_tab_id = state.owner_tab_id;
        let (fill, color1, color2) = (
            state.settings.color,
            state.settings.gradient.color1,
            state.settings.gradient.color2,
        );
        let Some(owner) = self.tabs.iter().position(|tab| tab.id == owner_tab_id) else {
            return Task::none();
        };
        let current = match slot {
            HatchColorSlot::Fill => match fill {
                HatchColor::UseCurrent => self.hatch_current_color(owner),
                HatchColor::Color(color) => color,
            },
            HatchColorSlot::Gradient1 => color1,
            HatchColorSlot::Gradient2 => color2,
        };
        self.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::OpenColorWindow(ColorPickTarget::Hatch(slot), current)))
    }

    /// Close "Select Color" when the HATCH window opened it; the colour
    /// window of anything else is left alone.
    pub(in crate::app) fn hatch_close_color_window(&mut self) {
        if matches!(
            self.colors.color_picker.as_ref().map(|picker| &picker.target),
            Some(ColorPickTarget::Hatch(_))
        ) {
            self.colors.color_picker = None;
        }
    }

    /// Add, Preview and "Click to set new origin" hide the window for a step
    /// on the drawing: its colour list and colour window go with it (the list
    /// would come back open, the colour window would float over the drawing).
    pub(in crate::app) fn hatch_hide_window(&mut self) {
        if let Some(state) = self.hatch_dialog.as_mut() {
            state.color_list = None;
        }
        self.hatch_close_color_window();
        self.active_modal = None;
    }

    /// Esc with the HATCH window up: an overlay above it closes first (the
    /// colour window, then an open colour list). `None` when there is none,
    /// and Esc goes on to the window itself (palette, then window).
    #[inline(never)]
    pub(in crate::app) fn hatch_dialog_escape_overlay(&mut self) -> Option<Task<Message>> {
        if self.colors.color_picker.is_some() {
            self.colors.color_picker = None;
            return Some(Task::none());
        }
        let closed = self
            .hatch_dialog
            .as_mut()
            .is_some_and(|state| state.color_list.take().is_some());
        closed.then(Task::none)
    }

    /// Enter with the HATCH window up: the colour window confirms its pending
    /// colour (Index page) or ignores Enter (True Color page); an open colour
    /// list closes; otherwise Enter is OK.
    #[inline(never)]
    pub(in crate::app) fn hatch_dialog_enter(&mut self) -> Task<Message> {
        // The colour window confirms its own pending colour (or ignores Enter
        // where there is none to confirm).
        if self.colors.color_picker.is_some() {
            return self.update(Message::ColorPicker(crate::ui::color_select::ColorPickerMsg::Ok));
        }
        let closed = self
            .hatch_dialog
            .as_mut()
            .is_some_and(|state| state.color_list.take().is_some());
        if closed {
            return Task::none();
        }
        self.update(Message::HatchDialogOk)
    }

    /// The drawing's current colour (CECOLOR) in tab `i`: what "Use Current"
    /// means. Not the ribbon's colour, which follows the selection (and HATCH
    /// keeps its preselected boundaries selected until OK).
    pub(in crate::app) fn hatch_current_color(&self, i: usize) -> Color {
        self.tabs[i].scene.session.document.header.current_entity_color
    }

    /// The colour the window draws "Use Current" with: the current colour of
    /// the owner tab's drawing (`ByLayer` once that tab is gone, when the
    /// window is about to be dropped anyway).
    pub(in crate::app) fn hatch_dialog_current_color(&self) -> Color {
        self.hatch_dialog
            .as_ref()
            .and_then(|state| self.tabs.iter().position(|tab| tab.id == state.owner_tab_id))
            .map_or(Color::ByLayer, |owner| self.hatch_current_color(owner))
    }

    /// The colour and transparency a hatch made by the window gets in tab
    /// `i` (the window's owner): "Use Current" is that drawing's current
    /// colour; a chosen colour is that colour. The transparency is the
    /// current one of that tab's drawing.
    pub(in crate::app) fn hatch_creation_style(
        &self,
        i: usize,
        color: HatchColor,
    ) -> (Color, Transparency) {
        let color = match color {
            HatchColor::UseCurrent => self.hatch_current_color(i),
            HatchColor::Color(color) => color,
        };
        (color, self.tabs[i].scene.session.document.current_entity_transparency())
    }

    /// The RGBA the preview of a pattern or solid is drawn with in tab `i`:
    /// the colour the hatch will be drawn with. ByLayer resolves through that
    /// tab's current layer (ByBlock falls back as the renderer draws it
    /// outside a block), colour 7 follows the tab's background as the
    /// renderer adapts it, and the preview is translucent like every other.
    pub(in crate::app) fn hatch_preview_rgba(&self, i: usize, color: HatchColor) -> [f32; 4] {
        let (color, _) = self.hatch_creation_style(i, color);
        let scene = &self.tabs[i].scene;
        let rgba = match color {
            Color::ByLayer => scene.layer_color(&self.tabs[i].active_layer),
            other => crate::scene::convert::tess_util::aci_to_rgba(&other),
        };
        let mut rgba = crate::scene::view::render::adapt_to_bg(rgba, scene.current_bg());
        rgba[3] = 0.75;
        rgba
    }
}

#[cfg(test)]
mod tests {
    use crate::app::{Message, OpenCADStudio};
    use document::types::Color;

    fn new_app() -> OpenCADStudio {
        let mut app = OpenCADStudio::new_for_test();
        app.tabs[0].is_start = false;
        app
    }

    /// A drawing holding one gradient hatch built straight in the document.
    fn app_with_gradient(stops: usize) -> (OpenCADStudio, document::Handle) {
        use crate::entities::hatch_fill::{apply_gradient, GradientSpec};
        use crate::scene::model::hatch_model::GradientKind;
        let mut app = new_app();
        let i = app.active_tab;
        let mut hatch = document::entities::Hatch::solid();
        apply_gradient(
            &mut hatch,
            &GradientSpec {
                kind: GradientKind::Linear,
                invert: false,
                one_color: false,
                color1: Color::Index(1),
                color2: Color::Index(5),
                tint: 1.0,
                angle_rad: 0.0,
                centered: true,
            },
        );
        hatch.gradient_color.colors.truncate(stops);
        let handle = app.tabs[i].scene.add_entity(document::EntityType::Hatch(Box::new(hatch)));
        app.tabs[i].scene.select_entity(handle, true);
        app.refresh_properties();
        (app, handle)
    }

    fn stops(app: &OpenCADStudio, handle: document::Handle) -> Vec<(f64, Color)> {
        match app.tabs[app.active_tab].scene.session.document.get_entity(handle) {
            Some(document::EntityType::Hatch(h)) => {
                h.gradient_color.colors.iter().map(|e| (e.value, e.color)).collect()
            }
            other => panic!("not a hatch: {other:?}"),
        }
    }

    #[test]
    fn the_panel_colour_fields_replace_one_stop() {
        let (mut app, handle) = app_with_gradient(2);
        let _ = app.update(Message::Prop(crate::ui::properties::PropMsg::ColorFieldChanged {
            field: "gradient_color_2".into(),
            color: Color::Index(3),
        }));
        assert_eq!(stops(&app, handle), vec![(0.0, Color::Index(1)), (1.0, Color::Index(3))]);
        let _ = app.update(Message::Prop(crate::ui::properties::PropMsg::ColorFieldChanged {
            field: "gradient_color_1".into(),
            color: Color::Index(2),
        }));
        assert_eq!(stops(&app, handle), vec![(0.0, Color::Index(2)), (1.0, Color::Index(3))]);
    }

    #[test]
    fn a_gradient_with_no_stops_gets_them_created() {
        let (mut app, handle) = app_with_gradient(0);
        let _ = app.update(Message::Prop(crate::ui::properties::PropMsg::ColorFieldChanged {
            field: "gradient_color_2".into(),
            color: Color::Index(3),
        }));
        assert_eq!(stops(&app, handle), vec![(0.0, Color::Index(7)), (1.0, Color::Index(3))]);
    }

    // ── Creation from the window (HATCH / GRADIENT) ────────────────────────

    use crate::app::ModalKind;
    use crate::entities::hatch_fill::{read_gradient, rgba_of, tinted_second_color, FillKind};
    use crate::modules::draw::draw::hatch_settings::{
        FillTab, HatchColor, HatchRegion, RegionOrigin,
    };
    use crate::scene::model::hatch_model::{GradientKind, HatchPattern};
    use crate::ui::window::hatch_dialog::{AddKind, Field};

    fn add_line(app: &mut OpenCADStudio, x1: f64, y1: f64, x2: f64, y2: f64) {
        let i = app.active_tab;
        app.tabs[i]
            .scene
            .add_entity(document::EntityType::Line(document::entities::Line::from_points(
                document::types::Vector3::new(x1, y1, 0.0),
                document::types::Vector3::new(x2, y2, 0.0),
            )));
    }

    fn app_with_rectangle() -> OpenCADStudio {
        let mut app = new_app();
        add_line(&mut app, 0.0, 0.0, 20.0, 0.0);
        add_line(&mut app, 20.0, 0.0, 20.0, 10.0);
        add_line(&mut app, 20.0, 10.0, 0.0, 10.0);
        add_line(&mut app, 0.0, 10.0, 0.0, 0.0);
        app
    }

    fn region() -> (HatchRegion, RegionOrigin) {
        (
            HatchRegion {
                rings: vec![vec![[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]]],
            },
            RegionOrigin::Points,
        )
    }

    /// Open the window with `command`, give it the rectangle and apply `fields`.
    fn open_with(app: &mut OpenCADStudio, command: &str, fields: &[Field]) {
        let _ = app.dispatch_command(command);
        app.hatch_dialog.as_mut().expect("the window opened").regions.push(region());
        for field in fields {
            let _ = app.update(Message::HatchDialogField(field.clone()));
        }
    }

    fn all_hatches(app: &OpenCADStudio) -> Vec<document::entities::Hatch> {
        app.tabs[app.active_tab]
            .scene
            .session
            .document
            .entities()
            .filter_map(|entity| match entity {
                document::EntityType::Hatch(hatch) => Some((**hatch).clone()),
                _ => None,
            })
            .collect()
    }

    fn the_hatch(app: &OpenCADStudio) -> document::entities::Hatch {
        let mut hatches = all_hatches(app);
        assert_eq!(hatches.len(), 1, "exactly one hatch was made");
        hatches.remove(0)
    }

    /// The scene model of the only hatch in the active tab.
    fn the_model(app: &OpenCADStudio) -> crate::scene::model::hatch_model::HatchModel {
        let hatches = &app.tabs[app.active_tab].scene.models.hatches;
        assert_eq!(hatches.len(), 1, "exactly one hatch model");
        hatches.values().next().unwrap().clone()
    }

    fn ok(app: &mut OpenCADStudio) {
        let _ = app.update(Message::HatchDialogOk);
    }

    /// Every vertex of the hatch's boundary paths, in world coordinates.
    fn world_boundary(hatch: &document::entities::Hatch) -> Vec<glam::DVec3> {
        use document::entities::BoundaryEdge;
        let plane = crate::entities::curve::ocs_plane(hatch.normal, hatch.elevation);
        let (origin, x, y) = (
            glam::DVec3::from_array(plane.origin),
            glam::DVec3::from_array(plane.x_axis),
            glam::DVec3::from_array(plane.y_axis),
        );
        let to_world = |u: f64, v: f64| origin + x * u + y * v;
        let mut points = Vec::new();
        for path in &hatch.paths {
            for edge in &path.edges {
                match edge {
                    BoundaryEdge::Line(line) => {
                        points.push(to_world(line.start.x, line.start.y));
                        points.push(to_world(line.end.x, line.end.y));
                    }
                    BoundaryEdge::Polyline(polyline) => {
                        points.extend(polyline.vertices.iter().map(|v| to_world(v.x, v.y)));
                    }
                    other => panic!("a straight boundary edge, got {other:?}"),
                }
            }
        }
        assert!(!points.is_empty(), "the hatch has a boundary");
        points
    }

    #[test]
    fn hatch_opens_on_the_hatch_tab_and_gradient_on_the_gradient_tab() {
        let mut app = app_with_rectangle();
        let _ = app.dispatch_command("HATCH");
        assert_eq!(app.hatch_dialog.as_ref().unwrap().settings.tab, FillTab::Hatch);
        assert_eq!(app.tabs[app.active_tab].last_cmd.as_deref(), Some("HATCH"));
        let _ = app.update(Message::CloseModal);
        let _ = app.dispatch_command("GRADIENT");
        assert_eq!(app.active_modal, Some(ModalKind::Hatch));
        assert_eq!(app.hatch_dialog.as_ref().unwrap().settings.tab, FillTab::Gradient);
        assert_eq!(app.tabs[app.active_tab].last_cmd.as_deref(), Some("GRADIENT"));
        assert!(app.tabs[app.active_tab].active_cmd.is_none());
    }

    #[test]
    fn the_remembered_tab_never_decides_how_the_window_opens() {
        let mut app = app_with_rectangle();
        app.hatch_last.tab = FillTab::Gradient;
        let _ = app.dispatch_command("HATCH");
        assert_eq!(app.hatch_dialog.as_ref().unwrap().settings.tab, FillTab::Hatch);
        let _ = app.update(Message::CloseModal);
        app.hatch_last.tab = FillTab::Hatch;
        let _ = app.dispatch_command("GRADIENT");
        assert_eq!(app.hatch_dialog.as_ref().unwrap().settings.tab, FillTab::Gradient);
    }

    #[test]
    fn the_gradient_tab_makes_a_gradient_whatever_the_pattern_name() {
        let mut app = app_with_rectangle();
        // The Hatch tab's pattern is SOLID, but the tab in force is Gradient.
        open_with(
            &mut app,
            "GRADIENT",
            &[Field::Pattern("SOLID".into()), Field::GradientShape(2)],
        );
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(FillKind::of(&hatch), FillKind::Gradient);
        assert_eq!(hatch.gradient_color.name, "INVCYLINDER");
    }

    #[test]
    fn the_hatch_tab_with_solid_makes_a_solid_and_not_a_gradient() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[Field::Pattern("SOLID".into())]);
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(FillKind::of(&hatch), FillKind::Solid);
        assert!(!hatch.gradient_color.enabled);
    }

    #[test]
    fn every_one_of_the_nine_shapes_is_made_and_read_back() {
        for (shape, (kind, invert)) in GradientKind::CHOICES.iter().copied().enumerate() {
            let mut app = app_with_rectangle();
            open_with(&mut app, "GRADIENT", &[Field::GradientShape(shape)]);
            ok(&mut app);
            let hatch = the_hatch(&app);
            assert_eq!(hatch.gradient_color.name, kind.dxf_name(invert), "shape {shape}");
            let read = read_gradient(&hatch);
            assert_eq!((read.kind, read.invert), (kind, invert), "shape {shape}");
            match the_model(&app).pattern {
                HatchPattern::Gradient { kind: k, invert: inv, .. } => {
                    assert_eq!((k, inv), (kind, invert), "shape {shape}: the scene model")
                }
                other => panic!("shape {shape}: a gradient model, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_one_colour_gradient_keeps_its_tint_and_ignores_the_hidden_colour() {
        let mut app = app_with_rectangle();
        let red = Color::Index(1);
        open_with(
            &mut app,
            "GRADIENT",
            &[
                Field::GradientOneColor(true),
                Field::GradientTint(0.25),
                Field::GradientColor1(red),
                Field::GradientColor2(Color::Index(3)),
                Field::GradientCentered(false),
                Field::GradientAngle("45".into()),
            ],
        );
        ok(&mut app);
        let hatch = the_hatch(&app);
        let g = &hatch.gradient_color;
        assert!(g.is_single_color);
        assert_eq!(g.color_tint, 0.25);
        // The scene model carries colours as RGBA and `add_hatch` writes the
        // stops from it: an index colour is stored as the true colour it shows.
        assert_eq!(g.colors[0].color, Color::Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(
            g.colors[1].color,
            tinted_second_color(rgba_of(red).unwrap(), 0.25),
            "the second stop is the tint, not Color 2"
        );
        assert_eq!(g.shift, 1.0);
        assert!((g.angle - 45f64.to_radians()).abs() < 1e-9);
        // The model the scene shows agrees with the stored one.
        match &the_model(&app).pattern {
            HatchPattern::Gradient { one_color, tint, shift, .. } => {
                assert!(*one_color);
                assert_eq!(*tint, 0.25);
                assert_eq!(*shift, 1.0);
            }
            other => panic!("a gradient model, got {other:?}"),
        }
    }

    #[test]
    fn a_two_colour_gradient_keeps_both_colours_and_its_centring() {
        let mut app = app_with_rectangle();
        let (first, second) = (Color::Index(1), Color::Rgb { r: 10, g: 200, b: 30 });
        open_with(
            &mut app,
            "GRADIENT",
            &[
                Field::GradientShape(3),
                Field::GradientColor1(first),
                Field::GradientColor2(second),
                Field::GradientTint(0.1),
                Field::GradientAngle("30".into()),
            ],
        );
        ok(&mut app);
        let hatch = the_hatch(&app);
        let g = &hatch.gradient_color;
        assert!(g.enabled && !g.is_single_color);
        assert_eq!(g.name, "SPHERICAL");
        // Index colour 1 is stored as the true colour it shows (see above);
        // a true colour is stored as it is.
        assert_eq!(
            g.colors.iter().map(|stop| (stop.value, stop.color)).collect::<Vec<_>>(),
            vec![(0.0, Color::Rgb { r: 255, g: 0, b: 0 }), (1.0, second)]
        );
        assert_eq!(g.shift, 0.0, "centred");
        assert!((g.angle - 30f64.to_radians()).abs() < 1e-9);
        assert!((hatch.pattern_angle - 30f64.to_radians()).abs() < 1e-9);
        let model = the_model(&app);
        assert_eq!(model.color, rgba_of(first).unwrap());
        match &model.pattern {
            HatchPattern::Gradient { color2, one_color, shift, kind, angle_deg, .. } => {
                assert_eq!(*color2, rgba_of(second).unwrap());
                assert!(!*one_color);
                assert_eq!(*shift, 0.0);
                assert_eq!(*kind, GradientKind::Spherical);
                assert!((*angle_deg - 30.0).abs() < 1e-4);
            }
            other => panic!("a gradient model, got {other:?}"),
        }
    }

    /// The drawing's current colour (CECOLOR) in the active tab, with the
    /// ribbon left on another colour: "Use Current" must read the drawing.
    fn set_current_colour(app: &mut OpenCADStudio, color: Color, ribbon: Color) {
        let i = app.active_tab;
        app.tabs[i].scene.session.document.header.current_entity_color = color;
        app.ribbon.active_color = ribbon;
    }

    #[test]
    fn use_current_follows_the_drawings_current_colour_and_a_chosen_colour_wins() {
        // Default current colour is ByLayer: the entity is ByLayer, as before.
        let mut app = app_with_rectangle();
        let i = app.active_tab;
        assert_eq!(app.tabs[i].scene.session.document.header.current_entity_color, Color::ByLayer);
        open_with(&mut app, "HATCH", &[]);
        ok(&mut app);
        assert_eq!(the_hatch(&app).common.color, Color::ByLayer);

        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(1), Color::Index(4));
        open_with(&mut app, "HATCH", &[]);
        ok(&mut app);
        assert_eq!(the_hatch(&app).common.color, Color::Index(1), "CECOLOR, not the ribbon");

        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::ByLayer, Color::Index(4));
        open_with(&mut app, "HATCH", &[]);
        ok(&mut app);
        assert_eq!(the_hatch(&app).common.color, Color::ByLayer, "CECOLOR, not the ribbon");

        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(1), Color::Index(4));
        open_with(&mut app, "HATCH", &[Field::Color(HatchColor::Color(Color::Index(3)))]);
        ok(&mut app);
        assert_eq!(the_hatch(&app).common.color, Color::Index(3));
    }

    #[test]
    fn use_current_also_applies_to_solids_and_separate_hatches() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(5), Color::Index(2));
        open_with(
            &mut app,
            "HATCH",
            &[Field::Pattern("SOLID".into()), Field::Separate(true)],
        );
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(hatch.common.color, Color::Index(5));
        assert!(hatch.is_solid);
    }

    /// A 20 x 10 rectangle of four lines of colour `color`, selected, with
    /// the properties refreshed as the app does after a selection (the ribbon
    /// then shows the selection's colour).
    fn app_with_selected_rectangle(color: Color) -> OpenCADStudio {
        let mut app = new_app();
        let i = app.active_tab;
        for (a, b, c, d) in [
            (0.0, 0.0, 20.0, 0.0),
            (20.0, 0.0, 20.0, 10.0),
            (20.0, 10.0, 0.0, 10.0),
            (0.0, 10.0, 0.0, 0.0),
        ] {
            let mut line = document::entities::Line::from_points(
                document::types::Vector3::new(a, b, 0.0),
                document::types::Vector3::new(c, d, 0.0),
            );
            line.common.color = color;
            let handle = app.tabs[i].scene.add_entity(document::EntityType::Line(line));
            app.tabs[i].scene.select_entity(handle, false);
        }
        app.refresh_properties();
        app
    }

    #[test]
    fn use_current_is_the_drawings_colour_not_the_preselected_objects() {
        for (case, fields) in [
            ("pattern", vec![]),
            ("solid", vec![Field::Pattern("SOLID".into())]),
            ("separate", vec![Field::Separate(true)]),
        ] {
            for (boundary, current) in [
                (Color::Index(1), Color::ByLayer),
                (Color::ByLayer, Color::Index(3)),
            ] {
                let mut app = app_with_selected_rectangle(boundary);
                let i = app.active_tab;
                app.tabs[i].scene.session.document.header.current_entity_color = current;
                // What the app shows with the rectangle selected.
                assert_eq!(app.ribbon.active_color, boundary, "{case}: the ribbon follows");
                let _ = app.dispatch_command("HATCH");
                assert_eq!(
                    app.hatch_dialog.as_ref().unwrap().regions.len(),
                    1,
                    "{case}: the preselection seeds the area"
                );
                for field in &fields {
                    let _ = app.update(Message::HatchDialogField(field.clone()));
                }
                ok(&mut app);
                let hatch = the_hatch(&app);
                assert_eq!(hatch.common.color, current, "{case}: boundary {boundary:?}");
                assert_eq!(hatch.is_solid, case == "solid", "{case}");
            }
        }
    }

    #[test]
    fn the_hatch_takes_the_current_transparency_of_its_drawing() {
        let mut app = app_with_rectangle();
        let i = app.active_tab;
        let half = document::types::Transparency::Explicit(128);
        assert!(app.tabs[i].scene.session.document.set_current_entity_transparency(half));
        open_with(&mut app, "HATCH", &[]);
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(hatch.common.transparency, half);
        assert_eq!(hatch.common.color, Color::ByLayer);
    }

    #[test]
    fn the_gradient_tab_does_not_use_the_fill_colour() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(1), Color::Index(1));
        open_with(
            &mut app,
            "GRADIENT",
            &[Field::Color(HatchColor::Color(Color::Index(3)))],
        );
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(hatch.common.color, Color::ByLayer);
        assert_eq!(FillKind::of(&hatch), FillKind::Gradient);
    }

    #[test]
    fn ok_leaves_one_undo_step() {
        let mut app = app_with_rectangle();
        let entities_before = app.tabs[app.active_tab].scene.session.document.entities().count();
        open_with(&mut app, "GRADIENT", &[]);
        let before = app.tabs[app.active_tab].history.undo_stack.len();
        ok(&mut app);
        assert_eq!(app.tabs[app.active_tab].history.undo_stack.len(), before + 1);
        assert_eq!(FillKind::of(&the_hatch(&app)), FillKind::Gradient);
        let _ = app.update(Message::History(crate::ui::messages::HistoryMsg::Undo));
        assert!(all_hatches(&app).is_empty(), "one undo removes the gradient");
        assert_eq!(
            app.tabs[app.active_tab].scene.session.document.entities().count(),
            entities_before,
            "and nothing else"
        );
    }

    #[test]
    fn dash_gradient_and_scripted_gradient_run_without_a_window() {
        let mut app = app_with_rectangle();
        let _ = app.dispatch_command("-GRADIENT");
        assert!(app.active_modal.is_none() && app.hatch_dialog.is_none());
        let i = app.active_tab;
        assert_eq!(app.tabs[i].active_cmd.as_ref().map(|c| c.name()), Some("GRADIENT"));
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));

        app.scripted_dispatch = true;
        let _ = app.dispatch_command("GRADIENT");
        app.scripted_dispatch = false;
        assert!(app.active_modal.is_none() && app.hatch_dialog.is_none());
        assert_eq!(app.tabs[i].active_cmd.as_ref().map(|c| c.name()), Some("GRADIENT"));
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));

        let _ = app.update(Message::Script(crate::ui::messages::ScriptMsg::Line("GRADIENT".into())));
        assert!(!app.scripted_dispatch, "the flag is restored afterwards");
        assert!(app.active_modal.is_none() && app.hatch_dialog.is_none());
        assert_eq!(app.tabs[i].active_cmd.as_ref().map(|c| c.name()), Some("GRADIENT"));
    }

    #[test]
    fn dash_gradient_makes_the_gradient_it_always_made() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(1), Color::Index(1));
        let _ = app.dispatch_command("-GRADIENT");
        let i = app.active_tab;
        let result = app.tabs[i]
            .active_cmd
            .as_mut()
            .expect("-GRADIENT runs")
            .on_point(glam::DVec3::new(10.0, 5.0, 0.0));
        let _ = app.apply_cmd_result(result);
        // Upstream v2026.45: GRADIENT is HATCH with a gradient; Enter commits.
        let _ = app.feed_command(crate::command::StepInput::Enter);
        let hatch = the_hatch(&app);
        let g = &hatch.gradient_color;
        assert!(g.enabled && !g.is_single_color);
        assert_eq!(g.name, "LINEAR");
        // Upstream v2026.45: -GRADIENT starts from GFCLR1 / GFCLR2 (ACI 5 and
        // 2, blue and yellow, as the reference does), stored as their RGB;
        // the window keeps its own defaults.
        assert_eq!(
            g.colors.iter().map(|stop| stop.color).collect::<Vec<_>>(),
            vec![Color::Rgb { r: 0, g: 0, b: 255 }, Color::Rgb { r: 255, g: 255, b: 0 }]
        );
        assert_eq!(hatch.common.color, Color::ByLayer, "the command line keeps ByLayer");
        assert_eq!(hatch.normal, document::types::Vector3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn dash_gradient_is_registered() {
        // The command's own registration carries both names...
        assert!(inventory::iter::<crate::command::CommandRegistration>().any(|registration| {
            registration.names.contains(&"GRADIENT") && registration.names.contains(&"-GRADIENT")
        }));
        // ...and the one-shot list of `app/commands/mod.rs` names it next to -HATCH.
        assert!(inventory::iter::<crate::command::CommandRegistration>().any(|registration| {
            registration.names.contains(&"-HATCH") && registration.names.contains(&"-GRADIENT")
        }));
    }

    #[test]
    fn the_remembered_settings_keep_both_tabs() {
        let mut app = app_with_rectangle();
        open_with(
            &mut app,
            "GRADIENT",
            &[
                Field::Scale("3".into()),
                Field::GradientShape(6),
                Field::Color(HatchColor::Color(Color::Index(2))),
            ],
        );
        ok(&mut app);
        assert_eq!(app.hatch_last.scale, "3");
        assert_eq!(app.hatch_last.gradient.shape, 6);
        assert_eq!(app.hatch_last.color, HatchColor::Color(Color::Index(2)));
        // Both tabs come back, on whichever tab the window opens.
        let _ = app.dispatch_command("HATCH");
        let settings = &app.hatch_dialog.as_ref().unwrap().settings;
        assert_eq!(settings.tab, FillTab::Hatch);
        assert_eq!((settings.scale.as_str(), settings.gradient.shape), ("3", 6));
    }

    #[test]
    fn preview_leaves_the_remembered_settings_and_add_takes_them() {
        let mut app = app_with_rectangle();
        let before = app.hatch_last.clone();
        open_with(&mut app, "GRADIENT", &[Field::GradientShape(4)]);
        let _ = app.update(Message::HatchDialogPreview);
        assert_eq!(app.hatch_last, before, "Preview remembers nothing");
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        let _ = app.update(Message::HatchDialogAdd(AddKind::Points));
        assert_eq!(app.hatch_last.gradient.shape, 4, "Add remembers");
        assert_eq!(app.hatch_last.tab, FillTab::Gradient);
    }

    #[test]
    fn add_pick_points_works_from_the_gradient_tab() {
        let mut app = app_with_rectangle();
        let _ = app.dispatch_command("GRADIENT");
        let _ = app.update(Message::HatchDialogAdd(AddKind::Points));
        let i = app.active_tab;
        let result = app.tabs[i]
            .active_cmd
            .as_mut()
            .expect("a collector is running")
            .on_point(glam::DVec3::new(10.0, 5.0, 0.0));
        let _ = app.apply_cmd_result(result);
        let _ = app.feed_command(crate::command::StepInput::Enter);
        let state = app.hatch_dialog.as_ref().unwrap();
        assert_eq!(state.regions.len(), 1);
        assert_eq!(state.settings.tab, FillTab::Gradient, "back on the same tab");
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(FillKind::of(&hatch), FillKind::Gradient);
        assert!(hatch.is_associative, "picked from lines: associative");
        assert_eq!(
            hatch.paths.iter().map(|path| path.boundary_handles.len()).sum::<usize>(),
            4,
            "the four lines are its boundary objects"
        );
    }

    #[test]
    fn the_collector_of_add_carries_no_preview_colour() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(1), Color::Index(1));
        let _ = app.dispatch_command("HATCH");
        let _ = app.update(Message::HatchDialogAdd(AddKind::Points));
        let i = app.active_tab;
        let collector = app.tabs[i].active_cmd.as_mut().expect("a collector is running");
        let _ = collector.on_point(glam::DVec3::new(10.0, 5.0, 0.0));
        let models = collector.hatch_panel().and_then(|p| p.hatch_preview_models()).expect("it previews the areas");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].color, [0.15, 0.55, 1.0, 0.75], "the collector's own blue");
    }

    #[test]
    fn separate_gradients_are_one_each() {
        let mut app = app_with_rectangle();
        let _ = app.dispatch_command("GRADIENT");
        let state = app.hatch_dialog.as_mut().unwrap();
        state.regions.push(region());
        state.regions.push((
            HatchRegion {
                rings: vec![vec![[30.0, 0.0], [50.0, 0.0], [50.0, 10.0], [30.0, 10.0]]],
            },
            RegionOrigin::Points,
        ));
        let _ = app.update(Message::HatchDialogField(Field::Separate(true)));
        let _ = app.update(Message::HatchDialogField(Field::GradientShape(1)));
        ok(&mut app);
        let hatches = all_hatches(&app);
        assert_eq!(hatches.len(), 2);
        assert!(hatches.iter().all(|h| FillKind::of(h) == FillKind::Gradient));
        assert!(hatches.iter().all(|h| h.gradient_color.name == "CYLINDER"));
        // One each: every hatch holds one of the two rectangles.
        let mut lowest_x: Vec<f64> = hatches
            .iter()
            .map(|h| world_boundary(h).iter().map(|p| p.x).fold(f64::INFINITY, f64::min))
            .collect();
        lowest_x.sort_by(f64::total_cmp);
        assert!((lowest_x[0] - 0.0).abs() < 1e-9 && (lowest_x[1] - 30.0).abs() < 1e-9);
    }

    #[test]
    fn a_gradient_keeps_the_island_style_and_its_island() {
        let mut app = app_with_rectangle();
        let _ = app.dispatch_command("GRADIENT");
        app.hatch_dialog.as_mut().unwrap().regions.push((
            HatchRegion {
                rings: vec![
                    vec![[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]],
                    vec![[5.0, 2.0], [15.0, 2.0], [15.0, 8.0], [5.0, 8.0]],
                ],
            },
            RegionOrigin::Points,
        ));
        let _ = app.update(Message::HatchDialogField(Field::IslandStyle(
            document::entities::HatchStyleType::Outer,
        )));
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(FillKind::of(&hatch), FillKind::Gradient);
        assert_eq!(hatch.style, document::entities::HatchStyleType::Outer);
        assert_eq!(hatch.paths.len(), 2, "outer boundary and island");
    }

    // Review focus: a gradient on a layout and on a rotated plane.
    #[test]
    fn a_gradient_in_a_layout_lies_on_the_default_plane() {
        let mut app = new_app();
        let i = app.active_tab;
        app.tabs[i].scene.session.current_layout = "Layout1".to_string();
        assert!(!app.tabs[i].editing_model_space(), "really in paper space");
        for (a, b, c, d) in [
            (0.0, 0.0, 20.0, 0.0),
            (20.0, 0.0, 20.0, 10.0),
            (20.0, 10.0, 0.0, 10.0),
            (0.0, 10.0, 0.0, 0.0),
        ] {
            add_line(&mut app, a, b, c, d);
        }
        open_with(&mut app, "GRADIENT", &[]);
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(hatch.normal, document::types::Vector3::new(0.0, 0.0, 1.0));
        assert_eq!(hatch.elevation, 0.0);
        assert_eq!(FillKind::of(&hatch), FillKind::Gradient);
        for point in world_boundary(&hatch) {
            assert!(point.z.abs() < 1e-9, "{point:?}");
            assert!((-1e-9..=20.0 + 1e-9).contains(&point.x), "{point:?}");
            assert!((-1e-9..=10.0 + 1e-9).contains(&point.y), "{point:?}");
        }
        let plane = the_model(&app).fill_plane.expect("the model knows its plane");
        assert_eq!(
            (plane.origin, plane.x_axis, plane.y_axis),
            ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        );
    }

    #[test]
    fn a_gradient_on_a_rotated_plane_is_not_made_on_the_xy_plane() {
        let mut app = new_app();
        let i = app.active_tab;
        // The XZ plane at y = 5: local x along world X, local y along world Z.
        let mut ucs = document::tables::Ucs::new("*ACTIVE*");
        ucs.origin = document::types::Vector3::new(0.0, 5.0, 0.0);
        ucs.x_axis = document::types::Vector3::new(1.0, 0.0, 0.0);
        ucs.y_axis = document::types::Vector3::new(0.0, 0.0, 1.0);
        app.tabs[i].active_ucs = Some(ucs);
        open_with(&mut app, "GRADIENT", &[]);
        ok(&mut app);
        let hatch = the_hatch(&app);
        assert_eq!(FillKind::of(&hatch), FillKind::Gradient);
        assert!(hatch.normal.z.abs() < 1.0e-9, "{:?}", hatch.normal);
        assert!(hatch.normal.y.abs() > 0.99, "{:?}", hatch.normal);
        // The plane passes through y = 5, and the 20 x 10 area lies on it.
        assert!((hatch.elevation - 5.0 * hatch.normal.y).abs() < 1e-9, "{}", hatch.elevation);
        let points = world_boundary(&hatch);
        for point in &points {
            assert!((point.y - 5.0).abs() < 1e-9, "on the plane y = 5: {point:?}");
            assert!((-1e-9..=20.0 + 1e-9).contains(&point.x), "{point:?}");
            assert!((-1e-9..=10.0 + 1e-9).contains(&point.z), "{point:?}");
        }
        let top = points.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((top - 10.0).abs() < 1e-9, "the area rises along world Z");
        // The scene model is drawn on the same plane.
        let plane = the_model(&app).fill_plane.expect("the model knows its plane");
        let normal = glam::DVec3::from_array(plane.x_axis)
            .cross(glam::DVec3::from_array(plane.y_axis))
            .normalize();
        assert!(normal.y.abs() > 0.99 && normal.z.abs() < 1e-9, "{normal:?}");
        assert!((plane.origin[1] - 5.0).abs() < 1e-9, "{:?}", plane.origin);
    }

    // ── Lifecycle of the Gradient window ──────────────────────────────────

    fn open_second_tab(app: &mut OpenCADStudio) -> (usize, usize) {
        let first = app.active_tab;
        let _ = app.push_test_document();
        let second = app.tabs.len() - 1;
        assert_ne!(first, second);
        (first, second)
    }

    #[test]
    fn the_style_and_the_preview_colour_are_read_from_the_given_tab() {
        let mut app = new_app();
        let (first, second) = open_second_tab(&mut app);
        let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(first)));
        assert_eq!(app.active_tab, first);
        // The second drawing: current colour ByLayer, a red layer 0 and its
        // own current transparency. The first (active) one: current colour
        // yellow. The ribbon shows yet another colour.
        app.tabs[second].scene.session.document.header.current_entity_color = Color::ByLayer;
        app.tabs[second].scene.session.document.layers.get_mut("0").unwrap().color = Color::Index(1);
        let quarter = document::types::Transparency::Explicit(64);
        assert!(app.tabs[second].scene.session.document.set_current_entity_transparency(quarter));
        app.tabs[first].scene.session.document.header.current_entity_color = Color::Index(2);
        app.ribbon.active_color = Color::Index(6);

        assert_eq!(app.hatch_current_color(second), Color::ByLayer);
        assert_eq!(app.hatch_current_color(first), Color::Index(2));
        assert_eq!(app.hatch_preview_rgba(second, HatchColor::UseCurrent), [1.0, 0.0, 0.0, 0.75]);
        assert_eq!(app.hatch_preview_rgba(first, HatchColor::UseCurrent), [1.0, 1.0, 0.0, 0.75]);
        assert_eq!(
            app.hatch_creation_style(second, HatchColor::UseCurrent),
            (Color::ByLayer, quarter)
        );
        assert_eq!(
            app.hatch_creation_style(first, HatchColor::UseCurrent),
            (Color::Index(2), document::types::Transparency::ByLayer)
        );
        assert_eq!(
            app.hatch_creation_style(first, HatchColor::Color(Color::Index(4))),
            (Color::Index(4), document::types::Transparency::ByLayer)
        );
        // "Use Current" follows that drawing's current colour; a chosen one
        // wins over it.
        app.tabs[second].scene.session.document.header.current_entity_color = Color::Index(5);
        assert_eq!(app.hatch_creation_style(second, HatchColor::UseCurrent).0, Color::Index(5));
        assert_eq!(app.hatch_preview_rgba(second, HatchColor::UseCurrent), [0.0, 0.0, 1.0, 0.75]);
        assert_eq!(
            app.hatch_preview_rgba(second, HatchColor::Color(Color::Index(3))),
            [0.0, 1.0, 0.0, 0.75]
        );
    }

    #[test]
    fn leaving_or_closing_the_tab_during_a_gradient_preview_abandons_it() {
        for close in [false, true] {
            let mut app = app_with_rectangle();
            let (first, second) = open_second_tab(&mut app);
            let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(first)));
            open_with(&mut app, "GRADIENT", &[]);
            let _ = app.update(Message::HatchDialogPreview);
            assert!(app.tabs[first].active_cmd.is_some(), "close={close}: preview runs");
            let first_id = app.tabs[first].id;
            if close {
                let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Close(first_id)));
                assert!(app.tabs.iter().all(|tab| tab.id != first_id), "owner closed");
            } else {
                let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(second)));
                assert!(app.tabs[first].active_cmd.is_none(), "owner's preview stopped");
                // Back on the owner, a late OK finds nothing to apply.
                let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(first)));
                let _ = app.update(Message::HatchDialogOk);
            }
            assert!(app.hatch_dialog.is_none(), "close={close}: state dropped");
            assert!(app.active_modal.is_none(), "close={close}: no window");
            assert!(
                app.tabs.iter().all(|tab| tab.scene.models.hatches.is_empty()),
                "close={close}: nothing was created anywhere"
            );
        }
    }

    #[test]
    fn a_window_command_typed_while_the_window_is_hidden_starts_afresh() {
        for (first, then, tab) in [
            ("HATCH", "GRADIENT", FillTab::Gradient),
            ("GRADIENT", "HATCH", FillTab::Hatch),
        ] {
            let mut app = app_with_rectangle();
            open_with(&mut app, first, &[]);
            let _ = app.update(Message::HatchDialogAdd(AddKind::Points));
            let i = app.active_tab;
            assert!(app.tabs[i].active_cmd.is_some(), "{first}: the collector runs");
            let _ = app.dispatch_command(then);
            let state = app.hatch_dialog.as_ref().expect("a window again");
            assert_eq!(state.settings.tab, tab, "{first} then {then}");
            assert!(state.regions.is_empty(), "{first} then {then}: a fresh window");
            assert!(app.tabs[i].active_cmd.is_none(), "{first} then {then}: collector gone");
            assert_eq!(app.active_modal, Some(ModalKind::Hatch));
            assert!(all_hatches(&app).is_empty());
        }
    }

    #[test]
    fn enter_is_ok_and_escape_creates_nothing_on_the_gradient_tab() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "GRADIENT", &[]);
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        assert!(app.hatch_dialog.is_none() && app.active_modal.is_none());
        assert!(all_hatches(&app).is_empty());

        open_with(&mut app, "GRADIENT", &[Field::GradientShape(5)]);
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Finalize));
        assert!(app.hatch_dialog.is_none());
        let hatch = the_hatch(&app);
        assert_eq!(FillKind::of(&hatch), FillKind::Gradient);
        assert_eq!(hatch.gradient_color.name, "CURVED");
    }

    // ── Preview ────────────────────────────────────────────────────────────

    fn preview_models(app: &mut OpenCADStudio) -> Vec<crate::scene::model::hatch_model::HatchModel> {
        let _ = app.update(Message::HatchDialogPreview);
        let i = app.active_tab;
        app.tabs[i]
            .active_cmd
            .as_ref()
            .expect("the preview runs")
            .hatch_panel()
            .and_then(|p| p.hatch_preview_models())
            .expect("it has models")
    }

    #[test]
    fn the_preview_of_a_pattern_uses_the_current_colour_or_the_layers() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(1), Color::Index(4));
        open_with(&mut app, "HATCH", &[]);
        let models = preview_models(&mut app);
        assert_eq!(models[0].color, [1.0, 0.0, 0.0, 0.75], "CECOLOR, not the ribbon");

        let mut app = app_with_rectangle();
        let i = app.active_tab;
        // A layer colour that is not the preview's old blue nor white.
        app.tabs[i].scene.session.document.layers.get_mut("0").unwrap().color = Color::Index(6);
        open_with(&mut app, "HATCH", &[]); // current colour ByLayer
        let mut layer = app.tabs[i].scene.layer_color(&app.tabs[i].active_layer);
        layer[3] = 0.75;
        assert_eq!(layer, [1.0, 0.0, 1.0, 0.75]);
        assert_eq!(preview_models(&mut app)[0].color, layer);
    }

    #[test]
    fn the_preview_uses_the_drawings_colour_not_the_preselected_objects() {
        for (boundary, current, expected) in [
            // Layer 0 is magenta below: ByLayer previews magenta.
            (Color::Index(1), Color::ByLayer, [1.0, 0.0, 1.0, 0.75]),
            (Color::ByLayer, Color::Index(3), [0.0, 1.0, 0.0, 0.75]),
        ] {
            let mut app = app_with_selected_rectangle(boundary);
            let i = app.active_tab;
            app.tabs[i].scene.session.document.layers.get_mut("0").unwrap().color = Color::Index(6);
            app.tabs[i].scene.session.document.header.current_entity_color = current;
            assert_eq!(app.ribbon.active_color, boundary, "the ribbon follows the selection");
            let _ = app.dispatch_command("HATCH");
            assert_eq!(app.hatch_dialog.as_ref().unwrap().regions.len(), 1);
            assert_eq!(preview_models(&mut app)[0].color, expected, "boundary {boundary:?}");
        }
    }

    #[test]
    fn the_preview_of_colour_7_is_adapted_to_the_background_like_the_hatch() {
        let white = [1.0, 1.0, 1.0, 0.75];
        let black = [0.0, 0.0, 0.0, 0.75];
        let dark = [0.1, 0.1, 0.1, 1.0];
        let light = [0.95, 0.95, 0.95, 1.0];
        for (case, layout, background, color, expected) in [
            ("model, dark", false, dark, HatchColor::UseCurrent, white),
            ("model, light", false, light, HatchColor::UseCurrent, black),
            ("model, light, chosen 7", false, light, HatchColor::Color(Color::Index(7)), black),
            ("model, light, red", false, light, HatchColor::Color(Color::Index(1)), [1.0, 0.0, 0.0, 0.75]),
            ("layout, white sheet", true, [1.0; 4], HatchColor::UseCurrent, black),
            ("layout, dark sheet", true, dark, HatchColor::UseCurrent, white),
        ] {
            let mut app = app_with_rectangle();
            let i = app.active_tab;
            // Current colour ByLayer on layer 0, colour 7: the default drawing.
            app.tabs[i].scene.session.document.layers.get_mut("0").unwrap().color = Color::Index(7);
            if layout {
                app.tabs[i].scene.session.current_layout = "Layout1".to_string();
                app.tabs[i].scene.view_state.paper_bg_color = background;
                app.tabs[i].scene.view_state.bg_color = dark; // must not be the one used
            } else {
                app.tabs[i].scene.view_state.bg_color = background;
                app.tabs[i].scene.view_state.paper_bg_color = [1.0; 4];
            }
            open_with(&mut app, "HATCH", &[Field::Color(color)]);
            assert_eq!(app.hatch_preview_rgba(i, color), expected, "{case}");
            assert_eq!(preview_models(&mut app)[0].color, expected, "{case}");
        }
    }

    #[test]
    fn the_gradient_preview_keeps_its_true_colours_on_a_light_background() {
        let mut app = app_with_rectangle();
        let i = app.active_tab;
        app.tabs[i].scene.view_state.bg_color = [0.95, 0.95, 0.95, 1.0];
        open_with(&mut app, "GRADIENT", &[Field::GradientColor1(Color::Index(7))]);
        assert_eq!(preview_models(&mut app)[0].color, [1.0, 1.0, 1.0, 0.75]);
    }

    #[test]
    fn the_preview_of_a_chosen_colour_is_that_colour() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[Field::Color(HatchColor::Color(Color::Index(3)))]);
        assert_eq!(preview_models(&mut app)[0].color, [0.0, 1.0, 0.0, 0.75]);
    }

    #[test]
    fn the_gradient_preview_shows_both_chosen_colours() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(5), Color::Index(5));
        open_with(
            &mut app,
            "GRADIENT",
            &[Field::GradientColor1(Color::Index(1)), Field::GradientColor2(Color::Index(3))],
        );
        let models = preview_models(&mut app);
        assert_eq!(models[0].color, [1.0, 0.0, 0.0, 0.75], "colour 1, not the fill colour");
        match &models[0].pattern {
            HatchPattern::Gradient { color2, .. } => assert_eq!(*color2, [0.0, 1.0, 0.0, 0.75]),
            other => panic!("a gradient preview, got {other:?}"),
        }
    }

    #[test]
    fn the_gradient_preview_shows_the_tint_of_a_one_colour_gradient() {
        let mut app = app_with_rectangle();
        let red = Color::Index(1);
        open_with(
            &mut app,
            "GRADIENT",
            &[
                Field::GradientOneColor(true),
                Field::GradientColor1(red),
                Field::GradientTint(0.5),
                Field::GradientColor2(Color::Index(3)),
            ],
        );
        let models = preview_models(&mut app);
        let mut expected = rgba_of(tinted_second_color(rgba_of(red).unwrap(), 0.5)).unwrap();
        expected[3] = 0.75;
        let previewed = match &models[0].pattern {
            HatchPattern::Gradient { color2, .. } => *color2,
            other => panic!("a gradient preview, got {other:?}"),
        };
        assert_eq!(previewed, expected);
        // A different hidden Color 2 previews the same.
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        let _ = app.update(Message::HatchDialogField(Field::GradientColor2(Color::Index(5))));
        match &preview_models(&mut app)[0].pattern {
            HatchPattern::Gradient { color2, .. } => assert_eq!(*color2, previewed),
            other => panic!("a gradient preview, got {other:?}"),
        }
        // And the hatch OK makes shows that same second colour.
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        ok(&mut app);
        match &the_model(&app).pattern {
            HatchPattern::Gradient { color2, .. } => {
                assert_eq!(color2[..3], previewed[..3], "preview and hatch agree")
            }
            other => panic!("a gradient model, got {other:?}"),
        }
    }

    // ── "Select Color" and the colour lists ────────────────────────────────

    use crate::app::ColorPickTarget;
    use crate::ui::window::hatch_dialog::HatchColorSlot;

    fn target_slot(app: &OpenCADStudio) -> Option<HatchColorSlot> {
        match app.colors.color_picker.as_ref().map(|picker| &picker.target) {
            Some(ColorPickTarget::Hatch(slot)) => Some(*slot),
            _ => None,
        }
    }

    fn open_picker(app: &mut OpenCADStudio, slot: HatchColorSlot) {
        let _ = app.update(Message::HatchDialogField(Field::SelectColor(slot)));
        assert_eq!(target_slot(app), Some(slot), "Select Color is open on the slot");
    }

    fn window_open(app: &OpenCADStudio) -> bool {
        app.active_modal == Some(ModalKind::Hatch) && app.hatch_dialog.is_some()
    }

    #[test]
    fn select_color_opens_the_colour_window_with_the_slots_colour_and_closes_the_list() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "GRADIENT", &[Field::GradientColor2(Color::Index(4))]);
        let _ = app.update(Message::HatchDialogField(Field::ColorList(Some(
            HatchColorSlot::Gradient2,
        ))));
        open_picker(&mut app, HatchColorSlot::Gradient2);
        assert_eq!(app.colors.color_picker.as_ref().unwrap().pending(), Color::Index(4));
        assert_eq!(app.hatch_dialog.as_ref().unwrap().color_list, None);
        // Each slot shows its own colour.
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::CloseColorPicker));
        let _ = app.update(Message::HatchDialogField(Field::GradientColor1(Color::Index(2))));
        open_picker(&mut app, HatchColorSlot::Gradient1);
        assert_eq!(app.colors.color_picker.as_ref().unwrap().pending(), Color::Index(2));
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::CloseColorPicker));
        let _ = app.update(Message::HatchDialogField(Field::Color(HatchColor::Color(
            Color::Index(5),
        ))));
        open_picker(&mut app, HatchColorSlot::Fill);
        assert_eq!(app.colors.color_picker.as_ref().unwrap().pending(), Color::Index(5));
    }

    // Controller's decision (replaces the letter of spec §4): "Use Current"
    // is the owner drawing's current colour (CECOLOR) everywhere in the
    // window, the colour window included; never the ribbon's colour, which
    // follows the selection.
    #[test]
    fn use_current_shows_the_drawings_current_colour_in_the_colour_window() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(6), Color::Index(2));
        open_with(&mut app, "HATCH", &[]);
        assert_eq!(app.hatch_dialog.as_ref().unwrap().settings.color, HatchColor::UseCurrent);
        open_picker(&mut app, HatchColorSlot::Fill);
        assert_eq!(
            app.colors.color_picker.as_ref().unwrap().pending(),
            Color::Index(6),
            "CECOLOR, not the ribbon"
        );
    }

    #[test]
    fn a_pick_reaches_the_slot_it_was_opened_for() {
        for (slot, read) in [
            (
                HatchColorSlot::Fill,
                (|a: &OpenCADStudio| {
                    let s = &a.hatch_dialog.as_ref().unwrap().settings;
                    s.color == HatchColor::Color(Color::Index(3))
                        && s.gradient.color1 != Color::Index(3)
                        && s.gradient.color2 != Color::Index(3)
                }) as fn(&OpenCADStudio) -> bool,
            ),
            (HatchColorSlot::Gradient1, |a| {
                let s = &a.hatch_dialog.as_ref().unwrap().settings;
                s.gradient.color1 == Color::Index(3)
                    && s.color == HatchColor::UseCurrent
                    && s.gradient.color2 != Color::Index(3)
            }),
            (HatchColorSlot::Gradient2, |a| {
                let s = &a.hatch_dialog.as_ref().unwrap().settings;
                s.gradient.color2 == Color::Index(3)
                    && s.color == HatchColor::UseCurrent
                    && s.gradient.color1 != Color::Index(3)
            }),
        ] {
            let mut app = app_with_rectangle();
            open_with(&mut app, "HATCH", &[]);
            open_picker(&mut app, slot);
            let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::ColorWindowPick(Color::Index(3), None)));
            assert!(read(&app), "{slot:?}");
            assert!(app.colors.color_picker.is_none(), "the colour window closed");
            assert!(window_open(&app), "the Hatch window is still there");
        }
    }

    #[test]
    fn a_gradient_colour_refuses_the_logical_colours() {
        for logical in [Color::ByLayer, Color::ByBlock, Color::None] {
            for slot in [HatchColorSlot::Gradient1, HatchColorSlot::Gradient2] {
                let mut app = app_with_rectangle();
                open_with(&mut app, "GRADIENT", &[]);
                let before = app.hatch_dialog.as_ref().unwrap().settings.clone();
                open_picker(&mut app, slot);
                let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::ColorWindowPick(logical, None)));
                assert_eq!(
                    app.hatch_dialog.as_ref().unwrap().settings,
                    before,
                    "{slot:?} {logical:?}"
                );
                assert!(app.colors.color_picker.is_none(), "{slot:?} {logical:?}");
                assert!(window_open(&app));
            }
        }
        // The fill colour does take ByLayer.
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::ColorWindowPick(Color::ByLayer, None)));
        assert_eq!(
            app.hatch_dialog.as_ref().unwrap().settings.color,
            HatchColor::Color(Color::ByLayer)
        );
    }

    #[test]
    fn a_pick_after_the_window_is_gone_does_nothing() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        app.hatch_dialog = None;
        let last = app.hatch_last.clone();
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::ColorWindowPick(Color::Index(3), None)));
        assert!(app.hatch_dialog.is_none());
        assert_eq!(app.hatch_last, last);
        assert!(all_hatches(&app).is_empty());
    }

    #[test]
    fn a_pick_in_hatch_edit_changes_the_edited_hatchs_colour() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        ok(&mut app);
        let i = app.active_tab;
        let handle = *app.tabs[i].scene.models.hatches.keys().next().unwrap();
        let _ = app.hatch_dialog_open_edit(handle);
        assert!(window_open(&app));
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::ColorWindowPick(Color::Index(3), None)));
        assert!(app.hatch_dialog.as_ref().unwrap().can_ok(), "the colour is a change");
        ok(&mut app);
        assert_eq!(the_hatch(&app).common.color, Color::Index(3));
    }

    // ── keys ───────────────────────────────────────────────────────────────

    #[test]
    fn escape_with_select_color_open_closes_only_the_colour_window() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "GRADIENT", &[Field::GradientShape(4)]);
        open_picker(&mut app, HatchColorSlot::Gradient1);
        let _ = app.update(Message::ColorPicker(crate::ui::color_select::ColorPickerMsg::Pick(Color::Index(3))));
        let before = app.hatch_dialog.as_ref().unwrap().settings.clone();
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        assert!(app.colors.color_picker.is_none());
        assert!(window_open(&app), "the Hatch window and its state stay");
        assert_eq!(app.hatch_dialog.as_ref().unwrap().settings, before, "nothing picked");
        assert_eq!(app.hatch_dialog.as_ref().unwrap().regions.len(), 1);
        // The next Esc closes the window as it always did.
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        assert!(app.hatch_dialog.is_none() && app.active_modal.is_none());
        assert!(all_hatches(&app).is_empty());
    }

    #[test]
    fn the_keyboard_escape_takes_the_same_path() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::Shortcut(crate::ui::window::shortcuts::ShortcutMsg::Pressed("ESCAPE".into())));
        assert!(app.colors.color_picker.is_none() && window_open(&app));
        let _ = app.update(Message::HatchDialogField(Field::ColorList(Some(HatchColorSlot::Fill))));
        let _ = app.update(Message::Shortcut(crate::ui::window::shortcuts::ShortcutMsg::Pressed("ESCAPE".into())));
        assert!(window_open(&app));
        assert_eq!(app.hatch_dialog.as_ref().unwrap().color_list, None);
    }

    #[test]
    fn escape_with_the_colour_list_open_closes_only_the_list() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        let _ = app.update(Message::HatchDialogField(Field::ColorList(Some(HatchColorSlot::Fill))));
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        assert!(window_open(&app));
        assert_eq!(app.hatch_dialog.as_ref().unwrap().color_list, None);
        assert_eq!(app.hatch_dialog.as_ref().unwrap().regions.len(), 1, "state kept");
        // Nothing open: Esc closes the window.
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Escape));
        assert!(app.hatch_dialog.is_none() && app.active_modal.is_none());
    }

    #[test]
    fn enter_with_select_color_open_confirms_the_colour_and_makes_no_hatch() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]); // a region is collected: OK would make a hatch
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::ColorPicker(crate::ui::color_select::ColorPickerMsg::Pick(Color::Index(3))));
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Finalize));
        assert!(app.colors.color_picker.is_none());
        assert_eq!(
            app.hatch_dialog.as_ref().unwrap().settings.color,
            HatchColor::Color(Color::Index(3))
        );
        assert!(window_open(&app));
        assert_eq!(all_hatches(&app).len(), 0, "Enter acted on the colour window only");
        // And the shortcut form of Enter does the same.
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::ColorPicker(crate::ui::color_select::ColorPickerMsg::Pick(Color::Index(5))));
        let _ = app.update(Message::Shortcut(crate::ui::window::shortcuts::ShortcutMsg::Pressed("ENTER".into())));
        assert!(app.colors.color_picker.is_none());
        assert_eq!(
            app.hatch_dialog.as_ref().unwrap().settings.color,
            HatchColor::Color(Color::Index(5))
        );
        assert!(window_open(&app));
        assert_eq!(all_hatches(&app).len(), 0);
    }

    #[test]
    fn enter_confirms_into_the_slot_the_window_was_opened_for() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "GRADIENT", &[]);
        let before = app.hatch_dialog.as_ref().unwrap().settings.clone();
        open_picker(&mut app, HatchColorSlot::Gradient2);
        let _ = app.update(Message::ColorPicker(crate::ui::color_select::ColorPickerMsg::Pick(Color::Index(3))));
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Finalize));
        let after = &app.hatch_dialog.as_ref().unwrap().settings;
        assert_eq!(after.gradient.color2, Color::Index(3));
        assert_eq!(after.gradient.color1, before.gradient.color1);
        assert_eq!(after.color, before.color);
        assert!(window_open(&app));
        assert!(all_hatches(&app).is_empty());
    }

    #[test]
    fn enter_with_the_colour_list_open_only_closes_it() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        let _ = app.update(Message::HatchDialogField(Field::ColorList(Some(HatchColorSlot::Fill))));
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Finalize));
        assert_eq!(app.hatch_dialog.as_ref().unwrap().color_list, None);
        assert_eq!(all_hatches(&app).len(), 0);
        assert!(window_open(&app));
        // With nothing open Enter is OK again.
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Finalize));
        assert_eq!(all_hatches(&app).len(), 1);
        assert_eq!(the_hatch(&app).pattern.name, "ANSI31");
    }

    // ── life cycle ─────────────────────────────────────────────────────────

    #[test]
    fn cancel_closes_the_colour_window_with_the_dialog() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        app.hatch_dialog_cancel();
        assert!(app.colors.color_picker.is_none() && app.hatch_dialog.is_none());
        assert!(app.active_modal.is_none());
        // The window's Cancel / X path (CloseModal) under the colour window.
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::CloseModal);
        assert!(app.colors.color_picker.is_none() && app.hatch_dialog.is_none());
        assert!(app.active_modal.is_none());
        assert!(all_hatches(&app).is_empty());
    }

    #[test]
    fn ok_with_a_stray_colour_window_closes_it() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        // The colour window covers OK; a message from elsewhere still lands.
        let _ = app.update(Message::HatchDialogOk);
        assert_eq!(all_hatches(&app).len(), 1);
        assert!(app.colors.color_picker.is_none(), "no colour window outlives the window");
        // The same on Hatch Edit.
        let i = app.active_tab;
        let handle = *app.tabs[i].scene.models.hatches.keys().next().unwrap();
        let _ = app.hatch_dialog_open_edit(handle);
        let _ = app.update(Message::HatchDialogField(Field::Scale("2".into())));
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::HatchDialogOk);
        assert!(app.hatch_dialog.is_none());
        assert!(app.colors.color_picker.is_none());
    }

    #[test]
    fn switching_tab_with_select_color_open_drops_everything() {
        let mut app = app_with_rectangle();
        let (first, second) = open_second_tab(&mut app);
        let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(first)));
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(second)));
        assert!(app.colors.color_picker.is_none(), "no stray colour window");
        assert!(app.hatch_dialog.is_none() && app.active_modal.is_none());
        // A late pick or Enter finds nothing to act on.
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::ColorWindowPick(Color::Index(3), None)));
        let _ = app.update(Message::CommandLine(crate::ui::command_line::CommandLineMsg::Finalize));
        assert!(app.hatch_dialog.is_none());
        assert!(app.tabs.iter().all(|tab| tab.scene.models.hatches.is_empty()));
    }

    #[test]
    fn closing_the_owner_tab_with_select_color_open_drops_everything() {
        for (case, dirty, close_all) in [
            ("close", false, false),
            ("close, dirty", true, false),
            ("close all, dirty, discard", true, true),
        ] {
            let mut app = app_with_rectangle();
            let (first, _second) = open_second_tab(&mut app);
            let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(first)));
            open_with(&mut app, "HATCH", &[]);
            open_picker(&mut app, HatchColorSlot::Fill);
            app.tabs[first].dirty = dirty;
            let owner_id = app.tabs[first].id;
            if close_all {
                let _ = app.update(Message::DocTab(crate::ui::messages::DocTabMsg::CloseAll));
                let _ = app.update(Message::UnsavedDialog(crate::ui::messages::UnsavedDialogMsg::Discard));
                assert!(app.tabs.iter().all(|tab| tab.id != owner_id), "{case}: discarded");
            } else {
                let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Close(owner_id)));
            }
            assert!(app.colors.color_picker.is_none(), "{case}: no stray colour window");
            assert!(app.hatch_dialog.is_none(), "{case}: state dropped");
            assert_ne!(app.active_modal, Some(ModalKind::Hatch), "{case}");
            assert!(app.tabs.iter().all(|tab| tab.scene.models.hatches.is_empty()), "{case}");
        }
    }

    #[test]
    fn select_color_opens_nothing_while_the_window_is_hidden_or_under_the_palette() {
        // Hidden behind "Add: Pick points": no colour window over the drawing.
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        let _ = app.update(Message::HatchDialogAdd(AddKind::Points));
        assert!(app.active_modal.is_none(), "the window is hidden");
        let _ = app.update(Message::HatchDialogField(Field::SelectColor(HatchColorSlot::Fill)));
        assert!(app.colors.color_picker.is_none());
        // Under the pattern palette.
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        let _ = app.update(Message::HatchDialogPalette(
            crate::ui::window::hatch_palette::PaletteAction::Open,
        ));
        let _ = app.update(Message::HatchDialogField(Field::SelectColor(HatchColorSlot::Fill)));
        assert!(app.colors.color_picker.is_none());
        assert!(window_open(&app));
    }

    #[test]
    fn a_window_command_with_select_color_open_starts_afresh() {
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.dispatch_command("GRADIENT");
        assert!(app.colors.color_picker.is_none(), "the old colour window went");
        let state = app.hatch_dialog.as_ref().expect("a window again");
        assert_eq!(state.settings.tab, FillTab::Gradient);
        assert!(state.regions.is_empty(), "a fresh window");
    }

    #[test]
    fn another_windows_colour_picker_is_not_touched_by_the_hatch_rules() {
        // Without a Hatch window, the window's clean-up leaves it alone.
        let mut app = app_with_rectangle();
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::OpenColorWindow(ColorPickTarget::Ribbon, Color::Index(1))));
        app.hatch_dialog_cancel(); // no Hatch window at all
        assert!(matches!(
            app.colors.color_picker.as_ref().map(|picker| &picker.target),
            Some(ColorPickTarget::Ribbon)
        ));
        let _ = app.update(Message::ColorWindow(crate::ui::messages::ColorWindowMsg::ColorWindowPick(Color::Index(3), None)));
        assert_eq!(app.ribbon.active_color, Color::Index(3), "its pick goes where it did");
    }

    // ── what the view is given, and the list when the window hides ────────

    // Controller's decision (replaces the plan's `ribbon.active_color`): the
    // window draws "Use Current" with the owner drawing's current colour.
    #[test]
    fn the_window_is_drawn_with_the_owner_drawings_current_colour() {
        let mut app = app_with_rectangle();
        set_current_colour(&mut app, Color::Index(6), Color::Index(2));
        open_with(&mut app, "HATCH", &[]);
        assert_eq!(app.hatch_dialog_current_color(), Color::Index(6), "CECOLOR, not the ribbon");
        // A preselection moves the ribbon, not the window's current colour.
        let mut app = app_with_selected_rectangle(Color::Index(1));
        let i = app.active_tab;
        app.tabs[i].scene.session.document.header.current_entity_color = Color::Index(3);
        let _ = app.dispatch_command("HATCH");
        assert_eq!(app.ribbon.active_color, Color::Index(1));
        assert_eq!(app.hatch_dialog_current_color(), Color::Index(3));
        // The owner tab's drawing, whichever tab is active.
        let mut app = app_with_rectangle();
        let (first, second) = open_second_tab(&mut app);
        let _ = app.update(Message::Tab(crate::ui::messages::TabMsg::Switch(first)));
        app.tabs[first].scene.session.document.header.current_entity_color = Color::Index(4);
        app.tabs[second].scene.session.document.header.current_entity_color = Color::Index(5);
        open_with(&mut app, "HATCH", &[]);
        app.active_tab = second;
        assert_eq!(app.hatch_dialog_current_color(), Color::Index(4));
    }

    #[test]
    fn hiding_the_window_closes_its_colour_list_and_colour_window() {
        use crate::modules::draw::draw::hatch_settings::OriginMode;
        let cases: [(&str, &str, fn() -> Message); 6] = [
            ("HATCH", "pick points", || Message::HatchDialogAdd(AddKind::Points)),
            ("HATCH", "select objects", || Message::HatchDialogAdd(AddKind::Objects)),
            ("HATCH", "preview", || Message::HatchDialogPreview),
            ("HATCH", "origin", || Message::HatchDialogPickOrigin),
            ("GRADIENT", "pick points", || Message::HatchDialogAdd(AddKind::Points)),
            ("GRADIENT", "preview", || Message::HatchDialogPreview),
        ];
        for (command, case, hide) in cases {
            let (slot, other) = match command {
                "HATCH" => (HatchColorSlot::Fill, HatchColorSlot::Fill),
                _ => (HatchColorSlot::Gradient1, HatchColorSlot::Gradient2),
            };
            let mut app = app_with_rectangle();
            open_with(&mut app, command, &[Field::OriginMode(OriginMode::Specified)]);
            // A colour window of the window left open, and a list open.
            open_picker(&mut app, slot);
            let _ = app.update(Message::HatchDialogField(Field::ColorList(Some(other))));
            assert_eq!(app.hatch_dialog.as_ref().unwrap().color_list, Some(other));
            let _ = app.update(hide());
            assert!(app.active_modal.is_none(), "{command} {case}: the window is hidden");
            let state = app.hatch_dialog.as_ref().expect("the state stays");
            assert_eq!(state.color_list, None, "{command} {case}: the list does not come back");
            assert!(
                app.colors.color_picker.is_none(),
                "{command} {case}: no colour window over the drawing"
            );
        }
    }

    #[test]
    fn opening_the_pattern_palette_closes_the_colour_list() {
        use crate::ui::window::hatch_palette::PaletteAction;
        let mut app = app_with_rectangle();
        open_with(&mut app, "HATCH", &[]);
        open_picker(&mut app, HatchColorSlot::Fill);
        let _ = app.update(Message::HatchDialogField(Field::ColorList(Some(HatchColorSlot::Fill))));
        let _ = app.update(Message::HatchDialogPalette(PaletteAction::Open));
        let state = app.hatch_dialog.as_ref().unwrap();
        assert!(state.palette.is_some(), "the palette is open");
        assert_eq!(state.color_list, None, "the list does not wait under it");
        assert!(app.colors.color_picker.is_none(), "nor the colour window above it");
        assert!(window_open(&app));
    }
}
