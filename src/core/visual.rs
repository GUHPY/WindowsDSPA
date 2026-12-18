use super::geometry::AlignmentGeometry;
use super::models::{AlignmentSpec, DisplayId, DisplayInfo, IntPoint, Point, Rect};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// One degree of freedom along a shared edge. The two local guide positions
/// encode a single desktop offset, regardless of which display is primary.
#[derive(Debug, Clone)]
pub struct VisualAlignment<'a> {
    pub reference: &'a DisplayInfo,
    pub target: &'a DisplayInfo,
    pub spec: AlignmentSpec,
}

impl<'a> VisualAlignment<'a> {
    pub fn new(reference: &'a DisplayInfo, target: &'a DisplayInfo, spec: AlignmentSpec) -> Self {
        Self {
            reference,
            target,
            spec,
        }
    }

    fn vertical(&self) -> bool {
        self.spec.edge.is_horizontal_arrangement()
    }

    pub fn reference_span(&self) -> f64 {
        if self.vertical() {
            self.reference.bounds.height
        } else {
            self.reference.bounds.width
        }
    }

    pub fn target_span(&self) -> f64 {
        if self.vertical() {
            self.target.bounds.height
        } else {
            self.target.bounds.width
        }
    }

    pub fn offset(&self) -> f64 {
        (self.reference_span() * self.spec.reference_anchor
            - self.target_span() * self.spec.target_anchor)
            .round()
    }

    /// Preserve the reference line when possible. When the moving line reaches
    /// an end, shift the reference instead so a short screen never traps it.
    pub fn setting_offset(&self, requested: f64) -> AlignmentSpec {
        let ref_span = self.reference_span();
        let target_span = self.target_span();
        let shared = AlignmentGeometry::DEFAULT_MIN_SHARED_EDGE_PX
            .min(ref_span.min(target_span) * 0.5);
        let value = requested
            .round()
            .clamp(shared - target_span, ref_span - shared);
        let low = value.max(0.0);
        let high = ref_span.min(target_span + value);
        let anchor = (self.spec.reference_anchor * ref_span).clamp(low, high);
        AlignmentSpec::new(
            self.spec.edge,
            anchor / ref_span,
            (anchor - value) / target_span,
        )
    }

    /// Positive motion moves the target guide down/right, so its desktop
    /// origin moves up/left by the same number of pixels.
    pub fn moving_guide(&self, by_pixels: f64) -> AlignmentSpec {
        self.setting_offset(self.offset() - by_pixels)
    }

    pub fn placing_guide(&self, at_fraction: f64, reference_line: bool) -> AlignmentSpec {
        let selected = AlignmentSpec::new(
            self.spec.edge,
            if reference_line {
                at_fraction
            } else {
                self.spec.reference_anchor
            },
            if reference_line {
                self.spec.target_anchor
            } else {
                at_fraction
            },
        );
        let next = VisualAlignment::new(self.reference, self.target, selected);
        next.setting_offset(next.offset())
    }

    /// Resulting `(reference_origin, target_origin)` in desktop pixels.
    /// Keeps the primary display anchored at `(0, 0)`. If neither display is
    /// primary (3+ monitors), keeps `reference` anchored where it is and moves `target`.
    pub fn positions(&self) -> (Point, Point) {
        let mut local_ref = self.reference.clone();
        local_ref.bounds.x = 0.0;
        local_ref.bounds.y = 0.0;

        let rel = AlignmentGeometry::compute_origin(
            &local_ref,
            self.target,
            self.spec,
            AlignmentGeometry::DEFAULT_MIN_SHARED_EDGE_PX,
        );

        if self.target.is_main {
            (Point::new(-rel.x, -rel.y), Point::ZERO)
        } else {
            (
                self.reference.bounds.origin(),
                Point::new(
                    self.reference.bounds.min_x() + rel.x,
                    self.reference.bounds.min_y() + rel.y,
                ),
            )
        }
    }

    pub fn matches_layout(&self) -> bool {
        let (ref_pos, target_pos) = self.positions();
        ref_pos == self.reference.bounds.origin() && target_pos == self.target.bounds.origin()
    }
}

/// Returns true if two desktop rectangles share a positive-length border segment.
pub fn rects_touch(a: Rect, b: Rect) -> bool {
    let eps = 1.5;
    let vertical_overlap = a.max_y().min(b.max_y()) - a.min_y().max(b.min_y());
    let horizontal_overlap = a.max_x().min(b.max_x()) - a.min_x().max(b.min_x());

    let touch_x = ((a.max_x() - b.min_x()).abs() <= eps || (b.max_x() - a.min_x()).abs() <= eps)
        && vertical_overlap > 0.0;
    let touch_y = ((a.max_y() - b.min_y()).abs() <= eps || (b.max_y() - a.min_y()).abs() <= eps)
        && horizontal_overlap > 0.0;
    touch_x || touch_y
}

fn rects_overlap_interior(a: Rect, b: Rect) -> bool {
    let overlap_x = a.max_x().min(b.max_x()) - a.min_x().max(b.min_x());
    let overlap_y = a.max_y().min(b.max_y()) - a.min_y().max(b.min_y());
    overlap_x > 1.0 && overlap_y > 1.0
}

/// Computes the set of display origin updates when moving `moving_id` to
/// `new_origin` while keeping `anchor_id` (and primary) fixed.
///
/// On 3+ monitor setups, any monitor that was only attached to the virtual
/// desktop *through* `moving_id` is translated by the same delta so it stays
/// glued to `moving_id` instead of detaching (which `SetDisplayConfig` rejects).
pub fn compute_connected_updates(
    displays: &[DisplayInfo],
    anchor_id: DisplayId,
    moving_id: DisplayId,
    new_origin: IntPoint,
) -> BTreeMap<DisplayId, IntPoint> {
    let mut updates = BTreeMap::new();
    let Some(moving) = displays.iter().find(|d| d.id == moving_id) else {
        return updates;
    };
    let old_origin = moving.bounds.int_origin();
    updates.insert(moving_id, new_origin);

    let dx = new_origin.x - old_origin.x;
    let dy = new_origin.y - old_origin.y;
    if displays.len() <= 2 || (dx == 0 && dy == 0) {
        return updates;
    }

    // Build touching graph on current non-mirrored displays.
    let active: Vec<&DisplayInfo> = displays.iter().filter(|d| !d.is_mirrored).collect();
    let mut adj: BTreeMap<DisplayId, Vec<DisplayId>> = BTreeMap::new();
    for i in 0..active.len() {
        for j in (i + 1)..active.len() {
            if rects_touch(active[i].bounds, active[j].bounds) {
                adj.entry(active[i].id).or_default().push(active[j].id);
                adj.entry(active[j].id).or_default().push(active[i].id);
            }
        }
    }

    // Find all displays reachable from anchored displays (anchor_id + main) without passing through moving_id.
    let mut anchored = BTreeSet::new();
    let mut queue = VecDeque::new();
    for d in &active {
        if (d.id == anchor_id || d.is_main) && d.id != moving_id && anchored.insert(d.id) {
            queue.push_back(d.id);
        }
    }
    while let Some(u) = queue.pop_front() {
        if let Some(neighbors) = adj.get(&u) {
            for &v in neighbors {
                if v != moving_id && anchored.insert(v) {
                    queue.push_back(v);
                }
            }
        }
    }

    // Any display reachable from moving_id (not in `anchored`) is a satellite carried along by moving_id.
    let mut satellites = BTreeSet::new();
    let mut sat_queue = VecDeque::new();
    sat_queue.push_back(moving_id);
    while let Some(u) = sat_queue.pop_front() {
        if let Some(neighbors) = adj.get(&u) {
            for &v in neighbors {
                if v != moving_id && !anchored.contains(&v) && satellites.insert(v) {
                    sat_queue.push_back(v);
                }
            }
        }
    }

    // Only carry satellites if none of them would overlap any anchored display after translation.
    let mut proposed = Vec::new();
    for d in &active {
        if satellites.contains(&d.id) {
            let cur = d.bounds.int_origin();
            let shifted_origin = IntPoint::new(cur.x + dx, cur.y + dy);
            let shifted_rect = d.bounds.with_origin(Point::from(shifted_origin));
            let overlaps = active
                .iter()
                .any(|other| anchored.contains(&other.id) && rects_overlap_interior(shifted_rect, other.bounds));
            if overlaps {
                return updates;
            }
            proposed.push((d.id, shifted_origin));
        }
    }
    for (id, pos) in proposed {
        updates.insert(id, pos);
    }
    updates
}
