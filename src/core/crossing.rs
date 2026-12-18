use super::models::{DisplayId, DisplayInfo, IntPoint, Point, RelativeEdge};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Affine mapping between two touching edges of two displays.
///
/// Given a normalized coordinate `t_ref` in `[0.0, 1.0]` along the touching edge
/// of the reference display (`0` = top/left, `1` = bottom/right), the physically
/// matching normalized coordinate on the target display's opposite edge is:
///
///   `t_target = slope * t_ref + intercept`
///
/// For two physically identical monitors sitting flush side-by-side (e.g. 27" 1080p
/// next to 27" 1440p), `slope = 1.0` and `intercept = 0.0` (0% -> 0%, 100% -> 100%).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SeamMapping {
    /// Edge of the reference display where the target display sits.
    pub edge: RelativeEdge,
    pub slope: f64,
    pub intercept: f64,
}

impl SeamMapping {
    /// Full-edge 1:1 proportional match (`0% -> 0%`, `100% -> 100%`).
    pub const fn full_edge(edge: RelativeEdge) -> Self {
        Self {
            edge,
            slope: 1.0,
            intercept: 0.0,
        }
    }

    /// Derive the exact affine mapping from two physical correspondence pairs
    /// `(ref_a -> target_a)` and `(ref_b -> target_b)` along the shared edge.
    /// Returns `None` if the two points are too close or inverted.
    pub fn from_two_points(
        edge: RelativeEdge,
        ref_a: f64,
        target_a: f64,
        ref_b: f64,
        target_b: f64,
    ) -> Option<Self> {
        let dr = ref_b - ref_a;
        let dt = target_b - target_a;
        if dr.abs() < 0.04 || dt.abs() < 0.04 {
            return None;
        }
        let slope = dt / dr;
        // Physical orientation along an edge is always monotonic (positive slope)
        // and within reasonable monitor size ratios (0.2x to 5.0x).
        if !(0.2..=5.0).contains(&slope) {
            return None;
        }
        let intercept = target_a - slope * ref_a;
        Some(Self {
            edge,
            slope,
            intercept,
        })
    }

    /// Map a normalized position on the reference edge into the target edge.
    /// Returns `None` if the mapped point falls outside `[0.0, 1.0]` (beyond the
    /// physical extent of the target monitor, with a tiny 0.5% edge tolerance).
    pub fn map_ref_to_target(&self, t_ref: f64) -> Option<f64> {
        let t = self.slope * t_ref + self.intercept;
        if (-0.005..=1.005).contains(&t) {
            Some(t.clamp(0.0, 1.0))
        } else {
            None
        }
    }

    /// Inverse mapping: map a normalized position on the target edge into the reference edge.
    pub fn map_target_to_ref(&self, t_target: f64) -> Option<f64> {
        if self.slope.abs() < 1e-6 {
            return None;
        }
        let t = (t_target - self.intercept) / self.slope;
        if (-0.005..=1.005).contains(&t) {
            Some(t.clamp(0.0, 1.0))
        } else {
            None
        }
    }
}

/// Persistent seam configuration keyed by hardware pair (`ref_hw.target_hw`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CrossingConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub seams: BTreeMap<String, StoredSeam>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredSeam {
    pub ref_key: String,
    pub target_key: String,
    pub mapping: SeamMapping,
}

impl CrossingConfig {
    pub fn default_storage_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("WindowsDSPA").join("crossing.json")
    }

    pub fn load_default() -> Self {
        let primary = Self::default_storage_path();
        if primary.exists() {
            return Self::load(&primary);
        }
        // Seamlessly migrate config saved under the earlier prototype folder name.
        if let Some(base) = std::env::var_os("APPDATA").map(PathBuf::from) {
            let legacy = base.join("Dispa").join("crossing.json");
            if legacy.exists() {
                return Self::load(&legacy);
            }
        }
        Self::default()
    }

    pub fn pair_id(ref_key: &str, target_key: &str) -> String {
        format!("{ref_key}.{target_key}")
    }

    pub fn load(path: impl AsRef<Path>) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(path, json)
    }

    /// Look up any stored seam connecting `a_key` and `b_key` (in either direction),
    /// returning it oriented with `a_key` as reference.
    pub fn get_for_pair(&self, a_key: &str, b_key: &str) -> Option<SeamMapping> {
        let direct = Self::pair_id(a_key, b_key);
        if let Some(s) = self.seams.get(&direct) {
            return Some(s.mapping);
        }
        let rev = Self::pair_id(b_key, a_key);
        if let Some(s) = self.seams.get(&rev) {
            // Invert mapping: t_b = slope * t_a + intercept => t_a = (1/slope)*t_b - intercept/slope
            if s.mapping.slope.abs() > 1e-6 {
                return Some(SeamMapping {
                    edge: s.mapping.edge.opposite(),
                    slope: 1.0 / s.mapping.slope,
                    intercept: -s.mapping.intercept / s.mapping.slope,
                });
            }
        }
        None
    }

    pub fn set_for_pair(&mut self, ref_key: &str, target_key: &str, mapping: SeamMapping) {
        // Remove any reverse-oriented entry for the same pair to avoid conflicts.
        self.seams.remove(&Self::pair_id(target_key, ref_key));
        self.seams.insert(
            Self::pair_id(ref_key, target_key),
            StoredSeam {
                ref_key: ref_key.to_string(),
                target_key: target_key.to_string(),
                mapping,
            },
        );
    }

    pub fn remove_for_pair(&mut self, a_key: &str, b_key: &str) -> bool {
        let r1 = self.seams.remove(&Self::pair_id(a_key, b_key)).is_some();
        let r2 = self.seams.remove(&Self::pair_id(b_key, a_key)).is_some();
        r1 || r2
    }
}

/// Runtime-resolved directional crossing link between two active monitors.
#[derive(Debug, Clone)]
pub struct ResolvedLink {
    pub ref_id: DisplayId,
    pub target_id: DisplayId,
    pub mapping: SeamMapping,
}

/// Pure, allocation-free cursor crossing resolver used by the Windows `WH_MOUSE_LL` hook.
#[derive(Debug, Clone)]
pub struct CrossingEngine {
    pub displays: Vec<DisplayInfo>,
    pub links: Vec<ResolvedLink>,
}

impl CrossingEngine {
    pub fn from_config(displays: Vec<DisplayInfo>, config: &CrossingConfig) -> Self {
        let mut links = Vec::new();
        for stored in config.seams.values() {
            let ref_d = displays
                .iter()
                .find(|d| !d.is_mirrored && d.hardware_key == stored.ref_key);
            let target_d = displays
                .iter()
                .find(|d| !d.is_mirrored && d.hardware_key == stored.target_key);
            if let (Some(a), Some(b)) = (ref_d, target_d)
                && a.id != b.id
            {
                links.push(ResolvedLink {
                    ref_id: a.id,
                    target_id: b.id,
                    mapping: stored.mapping,
                });
            }
        }
        Self { displays, links }
    }

    pub fn display_at(&self, pt: IntPoint) -> Option<DisplayId> {
        let x = pt.x as f64;
        let y = pt.y as f64;
        self.displays
            .iter()
            .find(|d| {
                !d.is_mirrored
                    && x >= d.bounds.min_x()
                    && x < d.bounds.max_x()
                    && y >= d.bounds.min_y()
                    && y < d.bounds.max_y()
            })
            .map(|d| d.id)
    }

    pub fn display_by_id(&self, id: DisplayId) -> Option<&DisplayInfo> {
        self.displays.iter().find(|d| d.id == id)
    }

    /// Evaluate whether a raw cursor movement from `prev_display` to candidate
    /// pixel `candidate` crossed a calibrated seam.
    ///
    /// Returns `Some((destination_display_id, warped_pixel))` if the cursor should
    /// be warped to the physically aligned position on the destination monitor.
    pub fn resolve_crossing(
        &self,
        prev_display: DisplayId,
        candidate: IntPoint,
    ) -> Option<(DisplayId, IntPoint)> {
        let src = self.display_by_id(prev_display)?;
        let sb = src.bounds;
        let cx = candidate.x as f64;
        let cy = candidate.y as f64;

        // Fast path: cursor is still strictly inside the current monitor.
        if cx >= sb.min_x() && cx < sb.max_x() && cy >= sb.min_y() && cy < sb.max_y() {
            return None;
        }

        // Determine which edge of `src` was crossed (pick the axis with the largest exit overshoot).
        let over_left = (sb.min_x() - cx).max(0.0);
        let over_right = (cx - (sb.max_x() - 1.0)).max(0.0);
        let over_top = (sb.min_y() - cy).max(0.0);
        let over_bottom = (cy - (sb.max_y() - 1.0)).max(0.0);

        let horiz = over_left.max(over_right);
        let vert = over_top.max(over_bottom);
        if horiz <= 0.0 && vert <= 0.0 {
            return None;
        }

        let exit_edge = if horiz >= vert {
            if over_left >= over_right {
                RelativeEdge::Left
            } else {
                RelativeEdge::Right
            }
        } else if over_top >= over_bottom {
            RelativeEdge::Top
        } else {
            RelativeEdge::Bottom
        };

        let overshoot = match exit_edge {
            RelativeEdge::Left => over_left,
            RelativeEdge::Right => over_right,
            RelativeEdge::Top => over_top,
            RelativeEdge::Bottom => over_bottom,
        }
        .max(1.0);

        // Normalized coordinate along the exited edge of `src`.
        let t_src = if exit_edge.is_horizontal_arrangement() {
            ((cy - sb.min_y()) / (sb.height - 1.0).max(1.0)).clamp(0.0, 1.0)
        } else {
            ((cx - sb.min_x()) / (sb.width - 1.0).max(1.0)).clamp(0.0, 1.0)
        };

        // Check every calibrated link touching `(prev_display, exit_edge)`.
        for link in &self.links {
            let (dst_id, t_dst) = if link.ref_id == prev_display && link.mapping.edge == exit_edge {
                let Some(t) = link.mapping.map_ref_to_target(t_src) else {
                    continue;
                };
                (link.target_id, t)
            } else if link.target_id == prev_display && link.mapping.edge.opposite() == exit_edge {
                let Some(t) = link.mapping.map_target_to_ref(t_src) else {
                    continue;
                };
                (link.ref_id, t)
            } else {
                continue;
            };

            let Some(dst) = self.display_by_id(dst_id) else {
                continue;
            };
            let db = dst.bounds;
            let enter_overshoot = overshoot.min(
                (if exit_edge.is_horizontal_arrangement() {
                    db.width
                } else {
                    db.height
                }) - 1.0,
            );

            let (nx, ny) = match exit_edge {
                // Exited Left of src -> enter Right side of dst
                RelativeEdge::Left => (
                    db.max_x() - enter_overshoot,
                    db.min_y() + t_dst * (db.height - 1.0),
                ),
                // Exited Right of src -> enter Left side of dst
                RelativeEdge::Right => (
                    db.min_x() + enter_overshoot - 1.0,
                    db.min_y() + t_dst * (db.height - 1.0),
                ),
                // Exited Top of src -> enter Bottom side of dst
                RelativeEdge::Top => (
                    db.min_x() + t_dst * (db.width - 1.0),
                    db.max_y() - enter_overshoot,
                ),
                // Exited Bottom of src -> enter Top side of dst
                RelativeEdge::Bottom => (
                    db.min_x() + t_dst * (db.width - 1.0),
                    db.min_y() + enter_overshoot - 1.0,
                ),
            };

            let clamped = IntPoint::new(
                (nx.round() as i32).clamp(db.min_x() as i32, db.max_x() as i32 - 1),
                (ny.round() as i32).clamp(db.min_y() as i32, db.max_y() as i32 - 1),
            );
            return Some((dst_id, clamped));
        }

        None
    }
}

/// Interactive state machine for 2-point visual seam calibration.
///
/// Step 1: User aligns a top/left reference guide (default 20%) with a click on target edge.
/// Step 2: User aligns a bottom/right reference guide (default 80%) with a second click on the same edge.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoPointCalibration {
    pub first_point: Option<(RelativeEdge, f64, f64)>,
}

impl TwoPointCalibration {
    pub const FIRST_DEFAULT_ANCHOR: f64 = 0.20;
    pub const SECOND_DEFAULT_ANCHOR: f64 = 0.80;

    pub const fn new() -> Self {
        Self { first_point: None }
    }

    pub fn step_number(&self) -> u8 {
        if self.first_point.is_none() { 1 } else { 2 }
    }

    /// Record a confirmed edge click `(edge, ref_anchor, target_anchor)`.
    /// Returns `Ok(Some(SeamMapping))` when step 2 finishes cleanly,
    /// `Ok(None)` when step 1 is recorded and step 2 should begin,
    /// or `Err(&'static str)` if the second click doesn't match the first edge or is too close.
    pub fn record_click(
        &mut self,
        edge: RelativeEdge,
        ref_anchor: f64,
        target_anchor: f64,
    ) -> Result<Option<SeamMapping>, &'static str> {
        match self.first_point {
            None => {
                self.first_point = Some((edge, ref_anchor, target_anchor));
                Ok(None)
            }
            Some((first_edge, r1, t1)) => {
                if edge != first_edge {
                    return Err("Click the same edge as Point 1 (or press Esc to restart).");
                }
                match SeamMapping::from_two_points(edge, r1, t1, ref_anchor, target_anchor) {
                    Some(mapping) => Ok(Some(mapping)),
                    None => Err("Pick a second point farther away from Point 1 along the edge."),
                }
            }
        }
    }
}

impl Default for TwoPointCalibration {
    fn default() -> Self {
        Self::new()
    }
}

/// Keep `Point` imported if needed for future helpers.
#[allow(dead_code)]
fn _point_marker(_: Point) {}
