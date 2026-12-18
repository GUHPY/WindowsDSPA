use super::models::{AlignmentSpec, DisplayInfo, Point, Rect, RelativeEdge};
use std::ops::RangeInclusive;

/// Pure mathematical engine for computing exact top-down virtual desktop origins.
///
/// Windows CCD (`DISPLAYCONFIG_SOURCE_MODE.position`) coordinate system:
/// - Origin (0, 0) is the top-left of the primary display.
/// - +X extends to the right; +Y extends downward.
/// - Adjacent displays share an exact edge with zero overlap.
pub struct AlignmentGeometry;

impl AlignmentGeometry {
    pub const DEFAULT_MIN_SHARED_EDGE_PX: f64 = 64.0;

    /// Compute the exact origin `(x, y)` for `target` so that `spec.target_anchor`
    /// on `target`'s touching edge lines up with `spec.reference_anchor` on
    /// `reference`'s touching edge, while guaranteeing at least `min_shared_edge`
    /// pixels of shared border so the displays stay touching.
    pub fn compute_origin(
        reference: &DisplayInfo,
        target: &DisplayInfo,
        spec: AlignmentSpec,
        min_shared_edge: f64,
    ) -> Point {
        let r = reference.bounds;
        let tw = target.bounds.width;
        let th = target.bounds.height;

        match spec.edge {
            RelativeEdge::Left => {
                let x = (r.min_x() - tw).round();
                let ref_y = r.min_y() + spec.reference_anchor * r.height;
                let raw_y = ref_y - spec.target_anchor * th;
                let clamped_y =
                    Self::clamp_touching_axis(raw_y, th, r.min_y(), r.max_y(), min_shared_edge);
                Point::new(x, clamped_y.round())
            }
            RelativeEdge::Right => {
                let x = r.max_x().round();
                let ref_y = r.min_y() + spec.reference_anchor * r.height;
                let raw_y = ref_y - spec.target_anchor * th;
                let clamped_y =
                    Self::clamp_touching_axis(raw_y, th, r.min_y(), r.max_y(), min_shared_edge);
                Point::new(x, clamped_y.round())
            }
            RelativeEdge::Top => {
                let y = (r.min_y() - th).round();
                let ref_x = r.min_x() + spec.reference_anchor * r.width;
                let raw_x = ref_x - spec.target_anchor * tw;
                let clamped_x =
                    Self::clamp_touching_axis(raw_x, tw, r.min_x(), r.max_x(), min_shared_edge);
                Point::new(clamped_x.round(), y)
            }
            RelativeEdge::Bottom => {
                let y = r.max_y().round();
                let ref_x = r.min_x() + spec.reference_anchor * r.width;
                let raw_x = ref_x - spec.target_anchor * tw;
                let clamped_x =
                    Self::clamp_touching_axis(raw_x, tw, r.min_x(), r.max_x(), min_shared_edge);
                Point::new(clamped_x.round(), y)
            }
        }
    }

    /// Infer an equivalent `AlignmentSpec` from the current desktop rectangles.
    pub fn infer_spec(reference: &DisplayInfo, target: &DisplayInfo) -> AlignmentSpec {
        let r = reference.bounds;
        let t = target.bounds;

        let dx = t.mid_x() - r.mid_x();
        let dy = t.mid_y() - r.mid_y();
        let norm_x = dx / ((r.width + t.width) * 0.5).max(1.0);
        let norm_y = dy / ((r.height + t.height) * 0.5).max(1.0);

        let edge = if norm_x.abs() >= norm_y.abs() {
            if dx < 0.0 {
                RelativeEdge::Left
            } else {
                RelativeEdge::Right
            }
        } else if dy < 0.0 {
            RelativeEdge::Top
        } else {
            RelativeEdge::Bottom
        };

        if edge.is_horizontal_arrangement() {
            let seam_min = r.min_y().max(t.min_y());
            let seam_max = r.max_y().min(t.max_y());
            let seam_y = if seam_max > seam_min {
                0.5 * (seam_min + seam_max)
            } else {
                r.mid_y()
            };
            let ref_anchor = (seam_y - r.min_y()) / r.height.max(1.0);
            let target_anchor = (seam_y - t.min_y()) / t.height.max(1.0);
            AlignmentSpec::new(edge, ref_anchor, target_anchor)
        } else {
            let seam_min = r.min_x().max(t.min_x());
            let seam_max = r.max_x().min(t.max_x());
            let seam_x = if seam_max > seam_min {
                0.5 * (seam_min + seam_max)
            } else {
                r.mid_x()
            };
            let ref_anchor = (seam_x - r.min_x()) / r.width.max(1.0);
            let target_anchor = (seam_x - t.min_x()) / t.width.max(1.0);
            AlignmentSpec::new(edge, ref_anchor, target_anchor)
        }
    }

    /// Compute the shared seam interval in global desktop coordinates for verifying cursor continuity.
    pub fn shared_seam_span(
        reference: Rect,
        target: Rect,
        edge: RelativeEdge,
    ) -> Option<RangeInclusive<f64>> {
        if edge.is_horizontal_arrangement() {
            let lo = reference.min_y().max(target.min_y());
            let hi = reference.max_y().min(target.max_y());
            (hi > lo).then_some(lo..=hi)
        } else {
            let lo = reference.min_x().max(target.min_x());
            let hi = reference.max_x().min(target.max_x());
            (hi > lo).then_some(lo..=hi)
        }
    }

    fn clamp_touching_axis(
        origin: f64,
        target_span: f64,
        ref_min: f64,
        ref_max: f64,
        min_shared: f64,
    ) -> f64 {
        let effective_shared = min_shared.min(target_span.min(ref_max - ref_min) * 0.5);
        let min_origin = ref_min - target_span + effective_shared;
        let max_origin = ref_max - effective_shared;
        origin.clamp(min_origin, max_origin)
    }
}
