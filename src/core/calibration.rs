use super::models::{AlignmentSpec, DisplayInfo, Point, RelativeEdge, Size};
use super::visual::VisualAlignment;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EdgeHit {
    Outside,
    Corner,
    Edge(AlignmentSpec),
}

/// Interactive hit testing in target-local top-down pixel coordinates.
/// The current OS display arrangement is deliberately not an input.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeCalibration {
    pub size: Size,
    pub reference_anchor: f64,
    pub pointer: Option<Point>,
    pressed_at: Option<Point>,
}

impl EdgeCalibration {
    pub fn new(size: Size) -> Self {
        Self {
            size,
            reference_anchor: 0.5,
            pointer: None,
            pressed_at: None,
        }
    }

    /// Active edge selection band thickness in target-local pixels.
    /// Scales naturally with resolution (up to 9% of shorter dimension, capped at 160px on 4K).
    pub fn band(&self) -> f64 {
        let min_dim = self.size.width.min(self.size.height);
        (min_dim * 0.09).clamp(64.0, 160.0).min(min_dim * 0.45)
    }

    pub fn hit(&self) -> EdgeHit {
        let Some(p) = self.pointer else {
            return EdgeHit::Outside;
        };
        if !p.x.is_finite()
            || !p.y.is_finite()
            || self.size.width <= 0.0
            || self.size.height <= 0.0
            || p.x < 0.0
            || p.x > self.size.width
            || p.y < 0.0
            || p.y > self.size.height
        {
            return EdgeHit::Outside;
        }

        let b = self.band();
        let side = p.x.min(self.size.width - p.x) <= b;
        let end = p.y.min(self.size.height - p.y) <= b;
        if side && end {
            return EdgeHit::Corner;
        }
        if !side && !end {
            return EdgeHit::Outside;
        }

        // Clicking the left edge of the target panel means the target is on the right of reference.
        let edge = if side {
            if p.x < self.size.width * 0.5 {
                RelativeEdge::Right
            } else {
                RelativeEdge::Left
            }
        } else if p.y < self.size.height * 0.5 {
            RelativeEdge::Bottom
        } else {
            RelativeEdge::Top
        };

        let target_anchor = if side {
            p.y / self.size.height
        } else {
            p.x / self.size.width
        };

        EdgeHit::Edge(AlignmentSpec::new(edge, self.reference_anchor, target_anchor))
    }

    pub fn hover(&mut self, position: Option<Point>) {
        self.pointer = position;
        if let Some(down) = self.pressed_at {
            let keep = match position {
                Some(pos) => {
                    (down.x - pos.x).hypot(down.y - pos.y) <= 8.0
                        && matches!(self.hit(), EdgeHit::Edge(_))
                }
                None => false,
            };
            if !keep {
                self.pressed_at = None;
            }
        }
    }

    pub fn press(&mut self, point: Point) {
        self.hover(Some(point));
        self.pressed_at = None;
        if matches!(self.hit(), EdgeHit::Edge(_)) {
            self.pressed_at = Some(point);
        }
    }

    pub fn release(&mut self, point: Point) -> bool {
        self.hover(Some(point));
        let down = self.pressed_at.take();
        let Some(down) = down else {
            return false;
        };
        let EdgeHit::Edge(release_spec) = self.hit() else {
            return false;
        };
        // Use the intended down position, not slight tremor during click release.
        self.pointer = Some(down);
        match self.hit() {
            EdgeHit::Edge(start_spec) if start_spec.edge == release_spec.edge => true,
            _ => {
                self.pointer = Some(point);
                false
            }
        }
    }

    pub fn move_reference(&mut self, steps: i32) {
        self.pressed_at = None;
        let tick = (self.reference_anchor * 20.0).round() as i32;
        let next = (tick + steps.clamp(-20, 20)).clamp(1, 19);
        self.reference_anchor = next as f64 / 20.0;
    }

    pub fn center_reference(&mut self) {
        self.pressed_at = None;
        self.reference_anchor = 0.5;
    }

    /// Fractions are invariant to resolution changes. Refuse a layout if the
    /// minimum shared edge clamp would silently shift the chosen alignment line.
    pub fn can_apply(
        spec: AlignmentSpec,
        reference: &DisplayInfo,
        target: &DisplayInfo,
    ) -> bool {
        if reference.id == target.id
            || reference.is_mirrored
            || target.is_mirrored
            || !(0.0..=1.0).contains(&spec.reference_anchor)
            || !(0.0..=1.0).contains(&spec.target_anchor)
            || reference.bounds.width <= 0.0
            || reference.bounds.height <= 0.0
            || target.bounds.width <= 0.0
            || target.bounds.height <= 0.0
        {
            return false;
        }
        let pair = VisualAlignment::new(reference, target, spec);
        let (ref_pos, target_pos) = pair.positions();
        let actual_offset = if spec.edge.is_horizontal_arrangement() {
            target_pos.y - ref_pos.y
        } else {
            target_pos.x - ref_pos.x
        };
        (actual_offset - pair.offset()).abs() < 0.5
    }
}
