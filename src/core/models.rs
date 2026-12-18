use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stable identifier for an active Windows display source within a session.
/// Combines adapter LUID (low/high) and VidPN source ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DisplayId {
    pub adapter_low: u32,
    pub adapter_high: i32,
    pub source_id: u32,
}

impl DisplayId {
    pub const fn new(adapter_low: u32, adapter_high: i32, source_id: u32) -> Self {
        Self {
            adapter_low,
            adapter_high,
            source_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn rounded(self) -> Self {
        Self {
            x: self.x.round(),
            y: self.y.round(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntPoint {
    pub x: i32,
    pub y: i32,
}

impl IntPoint {
    pub const ZERO: Self = Self { x: 0, y: 0 };

    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

impl From<Point> for IntPoint {
    fn from(p: Point) -> Self {
        Self {
            x: p.x.round() as i32,
            y: p.y.round() as i32,
        }
    }
}

impl From<IntPoint> for Point {
    fn from(p: IntPoint) -> Self {
        Self {
            x: p.x as f64,
            y: p.y as f64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// Top-down desktop rectangle in physical pixels.
/// Origin (0, 0) is the top-left of the primary display; +X right, +Y down.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn origin(&self) -> Point {
        Point::new(self.x, self.y)
    }

    pub fn int_origin(&self) -> IntPoint {
        IntPoint::new(self.x.round() as i32, self.y.round() as i32)
    }

    pub fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }

    pub fn min_x(&self) -> f64 {
        self.x
    }

    pub fn max_x(&self) -> f64 {
        self.x + self.width
    }

    pub fn mid_x(&self) -> f64 {
        self.x + self.width * 0.5
    }

    pub fn min_y(&self) -> f64 {
        self.y
    }

    pub fn max_y(&self) -> f64 {
        self.y + self.height
    }

    pub fn mid_y(&self) -> f64 {
        self.y + self.height * 0.5
    }

    pub fn with_origin(&self, origin: Point) -> Self {
        Self {
            x: origin.x,
            y: origin.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// Relative edge where the target display sits with respect to the reference display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelativeEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl RelativeEdge {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Above",
            Self::Bottom => "Below",
        }
    }

    pub const fn arrow_glyph(self) -> &'static str {
        match self {
            Self::Left => "\u{2190}",   // ←
            Self::Right => "\u{2192}",  // →
            Self::Top => "\u{2191}",    // ↑
            Self::Bottom => "\u{2193}", // ↓
        }
    }

    pub fn reference_position_label(self, ref_label: &str) -> String {
        match self {
            Self::Left => format!("{ref_label} on the left"),
            Self::Right => format!("{ref_label} on the right"),
            Self::Top => format!("{ref_label} above the display"),
            Self::Bottom => format!("{ref_label} below the display"),
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    /// True when the two displays are side-by-side horizontally (alignment shifts along Y).
    pub const fn is_horizontal_arrangement(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// Snapshot of a single active display's geometry and identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: DisplayId,
    /// Stable hardware fingerprint (EDID/device path + rotation) used to key saved presets.
    pub hardware_key: String,
    pub name: String,
    pub gdi_name: String,
    pub is_built_in: bool,
    pub is_main: bool,
    pub is_mirrored: bool,
    /// Physical desktop rectangle in pixels (matching SetDisplayConfig source mode).
    pub bounds: Rect,
    /// Monitor DPI scale factor (e.g. 1.0, 1.25, 1.5, 2.0).
    pub dpi_scale: f64,
    pub is_simulated: bool,
}

impl DisplayInfo {
    /// Short human label used in prompts (e.g. "Laptop" for built-in, or the monitor name).
    pub fn short_ref_name(&self) -> &str {
        if self.is_built_in {
            "Laptop"
        } else if !self.name.is_empty() {
            &self.name
        } else {
            "Primary"
        }
    }
}

/// Specification for aligning a target display relative to a reference display.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AlignmentSpec {
    /// Edge of the reference display where the target display sits.
    pub edge: RelativeEdge,
    /// Normalized anchor [0.0, 1.0] along the touching edge of the reference display.
    /// Horizontal arrangement: 0 = top, 1 = bottom. Vertical arrangement: 0 = left, 1 = right.
    pub reference_anchor: f64,
    /// Normalized anchor [0.0, 1.0] along the touching edge of the target display
    /// that physically lines up with `reference_anchor`.
    pub target_anchor: f64,
}

impl AlignmentSpec {
    pub fn new(edge: RelativeEdge, reference_anchor: f64, target_anchor: f64) -> Self {
        Self {
            edge,
            reference_anchor: reference_anchor.clamp(0.0, 1.0),
            target_anchor: target_anchor.clamp(0.0, 1.0),
        }
    }

    /// Geometry records the target display's edge relative to reference.
    /// Presets describe where the reference display sits relative to target.
    pub const fn reference_position(self) -> RelativeEdge {
        self.edge.opposite()
    }
}

/// Saved snapshot of active display origins for safe Undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrangementSnapshot {
    pub label: String,
    pub origins: BTreeMap<DisplayId, IntPoint>,
}

impl ArrangementSnapshot {
    pub fn capture(displays: &[DisplayInfo], label: impl Into<String>) -> Self {
        let origins = displays
            .iter()
            .map(|d| (d.id, d.bounds.int_origin()))
            .collect();
        Self {
            label: label.into(),
            origins,
        }
    }
}
