//! Area and perimeter shared by the AREA command and drawing fields.

use document::EntityType;
use glam::DVec3;
use ocs_geom::space::polygon;

use crate::entities::curve::entity_curve;
use crate::entities::traits::EntityTypeOps;

#[derive(Clone, Copy)]
pub struct AreaMeasurement {
    pub area: f64,
    pub perimeter: Option<f64>,
}

/// Area and perimeter of a ring of picked points.
///
/// Measured in space rather than in projection — a picked sequence need
/// not lie in a coordinate plane, and flattening it to XY first would
/// report its shadow.
pub fn point_measurement(points: &[DVec3], close_perimeter: bool) -> AreaMeasurement {
    if points.len() < 2 {
        return AreaMeasurement {
            area: 0.0,
            perimeter: Some(0.0),
        };
    }
    let ring: Vec<[f64; 3]> = points.iter().map(|p| [p.x, p.y, p.z]).collect();
    let perimeter = if close_perimeter {
        polygon::perimeter(&ring)
    } else {
        polygon::chain_length(&ring)
    };
    AreaMeasurement {
        area: polygon::area(&ring),
        perimeter: Some(perimeter),
    }
}

/// Area and perimeter of an entity whose geometry is a planar curve.
///
/// Both exact: the kernel measures the curve rather than a polygon
/// through some of its points, so a bulged polyline counts each arc's own
/// bite and length, and a spline is integrated rather than sampled.
fn curve_measurement(entity: &EntityType) -> Option<AreaMeasurement> {
    let curve = entity_curve(entity)?;
    let perimeter = curve.length();
    Some(AreaMeasurement {
        area: curve.curve.chord_closed_area()?.abs(),
        perimeter: perimeter.is_finite().then_some(perimeter),
    })
}

pub fn entity_measurement(entity: &EntityType) -> Option<AreaMeasurement> {
    // Anything the converter recognises is measured from its own curve.
    if let Some(measurement) = curve_measurement(entity) {
        return Some(measurement);
    }
    match entity {
        // What is left is the genuinely spatial: a 3D polyline, and a
        // spline whose points wander off any plane. Both are measured as
        // rings of points in space.
        EntityType::Polyline(polyline) => {
            let points = polyline
                .vertices
                .iter()
                .map(|vertex| DVec3::new(vertex.location.x, vertex.location.y, vertex.location.z))
                .collect::<Vec<_>>();
            Some(point_measurement(&points, polyline.is_closed()))
        }
        EntityType::Polyline3D(polyline) => {
            let points = polyline
                .vertices
                .iter()
                .map(|vertex| DVec3::new(vertex.position.x, vertex.position.y, vertex.position.z))
                .collect::<Vec<_>>();
            Some(point_measurement(&points, polyline.is_closed()))
        }
        EntityType::Spline(spline) => {
            let points = crate::entities::spline::measurement_polyline(spline)
                .into_iter()
                .map(|point| DVec3::new(point[0], point[1], point[2]))
                .collect::<Vec<_>>();
            Some(point_measurement(
                &points,
                spline.flags.closed || spline.flags.periodic,
            ))
        }
        _ => entity.mass_props().map(|props| AreaMeasurement {
            area: props.area,
            perimeter: Some(props.perimeter),
        }),
    }
}
