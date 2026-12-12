//! ArchLine: gradient fills written by `Scene::add_hatch` and read back by
//! `Scene::hatch_model_from_dxf` (one colour, tint, kind, inversion). They
//! build the model with `HatchCommand`, which sits above the renderer.

use crate::scene::model::hatch_model::HatchModel;
use crate::scene::Scene;
use document::{EntityType, Handle};
use crate::command::{CadCommand, CmdResult};
use crate::entities::hatch_fill::{rgba_of, tinted_second_color};
use crate::modules::draw::draw::hatch::HatchCommand;
use crate::scene::model::hatch_model::{GradientKind, HatchPattern};

/// The model a click inside a 10 x 10 square makes.
fn model() -> HatchModel {
    let ring = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let segments: Vec<ocs_geom::geom2d::Line> = ring
        .iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
        .take(ring.len())
        .map(|(start, end)| ocs_geom::geom2d::Line { start, end })
        .collect();
    let mut sources = rustc_hash::FxHashMap::default();
    sources.insert(
        document::Handle::new(1),
        crate::scene::BoundarySource {
            curves: segments
                .iter()
                .cloned()
                .map(ocs_geom::geom2d::Curve::Line)
                .collect(),
            segments,
        },
    );
    // GRADIENT is HATCH with a gradient fill (upstream v2026.45): a pick
    // collects the area, Enter commits it.
    let mut command =
        HatchCommand::new(sources, Vec::new(), None, crate::command::WorkingPlane::default())
            .gradient();
    let _ = command.on_point(glam::DVec3::new(5.0, 5.0, 0.0));
    match command.on_enter() {
        CmdResult::Edit(crate::command::result::DocumentEdit::CommitHatch(model)) => model,
        _ => panic!("expected CommitHatch"),
    }
}

fn with_pattern(mut model: HatchModel, pattern: HatchPattern) -> HatchModel {
    model.pattern = pattern;
    model
}

fn stored(scene: &Scene, handle: Handle) -> document::entities::Hatch {
    match scene.session.document.get_entity(handle) {
        Some(EntityType::Hatch(h)) => (**h).clone(),
        other => panic!("not a hatch: {other:?}"),
    }
}

#[test]
fn a_two_colour_gradient_is_written_with_both_stops_and_a_zero_tint_flag() {
    let mut scene = Scene::new();
    let handle = scene.add_hatch(model(), None, None);
    let h = stored(&scene, handle);
    assert!(h.gradient_color.enabled && h.is_solid);
    assert!(!h.gradient_color.is_single_color);
    assert_eq!(h.gradient_color.colors.len(), 2);
}

#[test]
fn a_one_colour_gradient_persists_the_flag_the_tint_and_the_tinted_stop() {
    let base = model();
    let HatchPattern::Gradient {
        angle_deg,
        kind,
        invert,
        shift,
        ..
    } = base.pattern.clone()
    else {
        panic!("a gradient")
    };
    // The model's first colour is a whole-byte colour, as a stored stop is.
    let color1 = crate::entities::hatch_fill::rgba_of(
        crate::entities::hatch_fill::DEFAULT_GRADIENT_COLOR1,
    )
    .unwrap();
    let tinted = tinted_second_color(color1, 0.25);
    let mut one = with_pattern(
        base,
        HatchPattern::Gradient {
            angle_deg,
            color2: rgba_of(tinted).unwrap(),
            kind,
            invert,
            shift,
            one_color: true,
            tint: 0.25,
        },
    );
    one.color = color1;
    let mut scene = Scene::new();
    let handle = scene.add_hatch(one, None, None);
    let h = stored(&scene, handle);
    assert!(h.gradient_color.is_single_color, "was never written before");
    assert_eq!(h.gradient_color.color_tint, 0.25);
    assert_eq!(h.gradient_color.colors[1].color, tinted);
    // The rebuilt model agrees.
    let rebuilt = scene.models.hatches.get(&handle).expect("model");
    let HatchPattern::Gradient {
        one_color,
        tint,
        color2,
        ..
    } = &rebuilt.pattern
    else {
        panic!("rebuilt as a gradient")
    };
    assert!(*one_color);
    assert_eq!(*tint, 0.25);
    assert_eq!(
        *color2,
        rgba_of(tinted).unwrap(),
        "the same second colour, to the bit"
    );
}

#[test]
fn the_kind_and_inversion_survive_the_round_trip() {
    let base = model();
    let HatchPattern::Gradient {
        angle_deg,
        color2,
        shift,
        one_color,
        tint,
        ..
    } = base.pattern.clone()
    else {
        panic!("a gradient")
    };
    let inverted = with_pattern(
        base,
        HatchPattern::Gradient {
            angle_deg,
            color2,
            shift,
            one_color,
            tint,
            kind: GradientKind::Cylinder,
            invert: true,
        },
    );
    let mut scene = Scene::new();
    let handle = scene.add_hatch(inverted, None, None);
    assert_eq!(stored(&scene, handle).gradient_color.name, "INVCYLINDER");
}

fn linear(
    model: HatchModel,
    color1: [f32; 4],
    color2: [f32; 4],
    one_color: bool,
    tint: f32,
) -> HatchModel {
    let HatchPattern::Gradient {
        angle_deg, shift, ..
    } = model.pattern.clone()
    else {
        panic!("a gradient")
    };
    let mut m = with_pattern(
        model,
        HatchPattern::Gradient {
            angle_deg,
            color2,
            shift,
            one_color,
            tint,
            kind: GradientKind::Linear,
            invert: true,
        },
    );
    m.color = color1;
    m
}

#[test]
fn an_inverted_linear_one_colour_gradient_is_rebuilt_as_one_not_flat() {
    let color1 = rgba_of(crate::entities::hatch_fill::DEFAULT_GRADIENT_COLOR1).unwrap();
    let tinted = rgba_of(tinted_second_color(color1, 0.25)).unwrap();
    let mut scene = Scene::new();
    let handle = scene.add_hatch(linear(model(), color1, tinted, true, 0.25), None, None);
    let rebuilt = scene.models.hatches.get(&handle).expect("model");
    let HatchPattern::Gradient {
        one_color,
        tint,
        color2,
        invert,
        kind,
        ..
    } = &rebuilt.pattern
    else {
        panic!("rebuilt as a gradient")
    };
    assert_eq!(rebuilt.color, color1);
    assert_eq!(*color2, tinted, "the effective second colour");
    assert_ne!(*color2, rebuilt.color, "not a flat fill");
    assert!(*one_color && *invert && *tint == 0.25);
    assert_eq!(*kind, GradientKind::Linear);
}

#[test]
fn an_inverted_linear_two_colour_gradient_keeps_the_same_two_ends() {
    let c1 = [0.30, 0.60, 0.95, 1.0];
    let c2 = [0.9, 0.1, 0.2, 1.0];
    let mut scene = Scene::new();
    let handle = scene.add_hatch(linear(model(), c1, c2, false, 1.0), None, None);
    let rebuilt = scene.models.hatches.get(&handle).expect("model");
    let HatchPattern::Gradient {
        color2, one_color, ..
    } = &rebuilt.pattern
    else {
        panic!("rebuilt as a gradient")
    };
    assert!(!*one_color);
    // Inverted linear is stored as swapped stops: the visual start is c2.
    let byte = |c: [f32; 4]| [c[0], c[1], c[2]].map(|v| (v * 255.0).round() as u8);
    assert_eq!(byte(rebuilt.color), byte(c2));
    assert_eq!(byte(*color2), byte(c1));
}

#[test]
fn a_one_colour_linear_gradient_from_another_program_is_recomputed_from_stop_zero() {
    let mut scene = Scene::new();
    let handle = scene.add_hatch(model(), None, None);
    let mut dxf = stored(&scene, handle);
    let stop0 = document::types::Color::Rgb {
        r: 10,
        g: 20,
        b: 30,
    };
    let stop1 = document::types::Color::Rgb { r: 200, g: 0, b: 0 };
    dxf.gradient_color.is_single_color = true;
    dxf.gradient_color.color_tint = 0.25;
    dxf.gradient_color.colors[0].color = stop0;
    dxf.gradient_color.colors[1].color = stop1;
    let rebuilt = Scene::hatch_model_from_dxf(&dxf, [1.0; 4]).expect("model");
    let HatchPattern::Gradient {
        color2,
        invert,
        one_color,
        ..
    } = &rebuilt.pattern
    else {
        panic!("a gradient")
    };
    assert_eq!(rebuilt.color, rgba_of(stop0).unwrap());
    assert!(!*invert && *one_color);
    assert_eq!(
        *color2,
        rgba_of(tinted_second_color(rgba_of(stop0).unwrap(), 0.25)).unwrap()
    );
}
