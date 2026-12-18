pub mod calibration;
pub mod crossing;
pub mod geometry;
pub mod memory;
pub mod models;
pub mod visual;

pub use calibration::{EdgeCalibration, EdgeHit};
pub use crossing::{
    CrossingConfig, CrossingEngine, ResolvedLink, SeamMapping, StoredSeam, TwoPointCalibration,
};
pub use geometry::AlignmentGeometry;
pub use memory::LayoutMemory;
pub use models::{
    AlignmentSpec, ArrangementSnapshot, DisplayId, DisplayInfo, IntPoint, Point, Rect,
    RelativeEdge, Size,
};
pub use visual::{VisualAlignment, compute_connected_updates, rects_touch};

#[cfg(test)]
mod tests {
    use super::*;

    fn laptop(is_main: bool, origin: Point) -> DisplayInfo {
        DisplayInfo {
            id: DisplayId::new(1, 0, 0),
            hardware_key: "LGD-0001-0".into(),
            name: "Built-in Display".into(),
            gdi_name: r"\\.\DISPLAY1".into(),
            is_built_in: true,
            is_main,
            is_mirrored: false,
            bounds: Rect::new(origin.x, origin.y, 1920.0, 1200.0),
            dpi_scale: 1.5,
            is_simulated: false,
        }
    }

    fn external(is_main: bool, origin: Point) -> DisplayInfo {
        DisplayInfo {
            id: DisplayId::new(1, 0, 1),
            hardware_key: "DEL-4200-0".into(),
            name: "DELL U2723QE".into(),
            gdi_name: r"\\.\DISPLAY2".into(),
            is_built_in: false,
            is_main,
            is_mirrored: false,
            bounds: Rect::new(origin.x, origin.y, 3840.0, 2160.0),
            dpi_scale: 1.5,
            is_simulated: false,
        }
    }

    #[test]
    fn right_edge_center_alignment() {
        let a = laptop(true, Point::ZERO);
        let b = external(false, Point::new(1920.0, 0.0));
        let spec = AlignmentSpec::new(RelativeEdge::Right, 0.5, 0.5);
        let origin = AlignmentGeometry::compute_origin(&a, &b, spec, 64.0);
        assert_eq!(origin.x, 1920.0);
        // laptop midY = 600, external half height = 1080 => -480
        assert_eq!(origin.y, -480.0);
    }

    #[test]
    fn left_edge_bottom_aligned() {
        let a = laptop(true, Point::ZERO);
        let b = external(false, Point::new(-3840.0, 0.0));
        let spec = AlignmentSpec::new(RelativeEdge::Left, 1.0, 1.0);
        let origin = AlignmentGeometry::compute_origin(&a, &b, spec, 64.0);
        assert_eq!(origin.x, -3840.0);
        // 1200 - 2160 = -960
        assert_eq!(origin.y, -960.0);
    }

    #[test]
    fn top_and_bottom_edge_alignments() {
        let a = laptop(true, Point::ZERO);
        let b = external(false, Point::new(0.0, -2160.0));

        let top = AlignmentGeometry::compute_origin(
            &a,
            &b,
            AlignmentSpec::new(RelativeEdge::Top, 0.5, 0.5),
            64.0,
        );
        assert_eq!(top, Point::new(-960.0, -2160.0));

        let bottom = AlignmentGeometry::compute_origin(
            &a,
            &b,
            AlignmentSpec::new(RelativeEdge::Bottom, 0.0, 0.0),
            64.0,
        );
        assert_eq!(bottom, Point::new(0.0, 1200.0));
    }

    #[test]
    fn extreme_anchor_preserves_minimum_shared_border() {
        let a = laptop(true, Point::ZERO);
        let b = external(false, Point::new(1920.0, 0.0));
        let spec = AlignmentSpec::new(RelativeEdge::Right, 0.0, 1.0);
        let origin = AlignmentGeometry::compute_origin(&a, &b, spec, 64.0);
        let target_rect = b.bounds.with_origin(origin);
        let seam = AlignmentGeometry::shared_seam_span(a.bounds, target_rect, RelativeEdge::Right)
            .expect("seam must remain non-empty");
        assert!(*seam.end() - *seam.start() >= 64.0);
        // And can_apply should reject because clamping moved the chosen line.
        assert!(!EdgeCalibration::can_apply(spec, &a, &b));
    }

    #[test]
    fn external_primary_keeps_zero_origin() {
        for edge in RelativeEdge::ALL {
            let spec = AlignmentSpec::new(edge, 0.5, 0.5);
            let a_reg = laptop(true, Point::ZERO);
            let b_reg = external(false, Point::new(1920.0, 0.0));
            let (_, target_reg) = VisualAlignment::new(&a_reg, &b_reg, spec).positions();

            let a_rev = laptop(false, Point::new(-1920.0, 0.0));
            let b_rev = external(true, Point::ZERO);
            let (ref_rev, target_rev) = VisualAlignment::new(&a_rev, &b_rev, spec).positions();

            assert_eq!(target_rev, Point::ZERO);
            assert_eq!(ref_rev, Point::new(-target_reg.x, -target_reg.y));

            let mut placed_a = a_rev.clone();
            placed_a.bounds = placed_a.bounds.with_origin(ref_rev);
            assert!(VisualAlignment::new(&placed_a, &b_rev, spec).matches_layout());
        }
    }

    #[test]
    fn edge_calibration_hit_testing_and_click_lifecycle() {
        let mut cal = EdgeCalibration::new(Size::new(2560.0, 1440.0));
        assert_eq!(cal.hit(), EdgeHit::Outside);

        // Center is outside
        cal.hover(Some(Point::new(1280.0, 720.0)));
        assert_eq!(cal.hit(), EdgeHit::Outside);

        // Corner is rejected
        cal.hover(Some(Point::new(10.0, 10.0)));
        assert_eq!(cal.hit(), EdgeHit::Corner);

        // Left edge of external => external is on the right of reference
        cal.press(Point::new(20.0, 720.0));
        assert!(matches!(
            cal.hit(),
            EdgeHit::Edge(spec) if spec.edge == RelativeEdge::Right && (spec.target_anchor - 0.5).abs() < 1e-6
        ));
        // Slight tremor on release preserves down anchor
        assert!(cal.release(Point::new(22.0, 724.0)));
        assert!(matches!(
            cal.hit(),
            EdgeHit::Edge(spec) if (spec.target_anchor - 0.5).abs() < 1e-6
        ));

        // Reference steps stay in [0.05, 0.95]
        cal.move_reference(-100);
        assert!((cal.reference_anchor - 0.05).abs() < 1e-6);
        cal.move_reference(100);
        assert!((cal.reference_anchor - 0.95).abs() < 1e-6);
        cal.center_reference();
        assert!((cal.reference_anchor - 0.5).abs() < 1e-6);
    }

    #[test]
    fn layout_memory_persists_per_pair_and_slot() {
        let temp_path = std::env::temp_dir().join(format!(
            "dispa_test_layouts_{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&temp_path);

        let mut mem = LayoutMemory::load("pair-a", &temp_path);
        let spec = AlignmentSpec::new(RelativeEdge::Right, 0.4, 0.6); // reference is Left
        mem.save(spec).unwrap();

        let reloaded = LayoutMemory::load("pair-a", &temp_path);
        assert_eq!(reloaded.get(RelativeEdge::Left), Some(spec));
        assert_eq!(reloaded.get(RelativeEdge::Right), None);

        let other_pair = LayoutMemory::load("pair-b", &temp_path);
        assert_eq!(other_pair.get(RelativeEdge::Left), None);

        let _ = std::fs::remove_file(&temp_path);
    }

    #[test]
    fn three_monitor_chain_carries_satellite_when_middle_moves() {
        let main = DisplayInfo {
            id: DisplayId::new(1, 0, 0),
            hardware_key: "main".into(),
            name: "Main 27".into(),
            gdi_name: r"\\.\DISPLAY1".into(),
            is_built_in: false,
            is_main: true,
            is_mirrored: false,
            bounds: Rect::new(0.0, 0.0, 2560.0, 1440.0),
            dpi_scale: 1.0,
            is_simulated: false,
        };
        let left = DisplayInfo {
            id: DisplayId::new(1, 0, 1),
            hardware_key: "left".into(),
            name: "Left 27".into(),
            gdi_name: r"\\.\DISPLAY2".into(),
            is_built_in: false,
            is_main: false,
            is_mirrored: false,
            bounds: Rect::new(-1920.0, 157.0, 1920.0, 1080.0),
            dpi_scale: 1.0,
            is_simulated: false,
        };
        let top_bar = DisplayInfo {
            id: DisplayId::new(1, 0, 2),
            hardware_key: "top".into(),
            name: "Edge Bar".into(),
            gdi_name: r"\\.\DISPLAY3".into(),
            is_built_in: false,
            is_main: false,
            is_mirrored: false,
            bounds: Rect::new(-4380.0, -563.0, 2560.0, 720.0),
            dpi_scale: 1.0,
            is_simulated: false,
        };
        let all = vec![main.clone(), left.clone(), top_bar.clone()];

        // Moving `left` down by 43px should carry `top_bar` down by 43px too so they stay touching.
        let updates = compute_connected_updates(&all, main.id, left.id, IntPoint::new(-1920, 200));
        assert_eq!(updates.get(&left.id), Some(&IntPoint::new(-1920, 200)));
        assert_eq!(updates.get(&top_bar.id), Some(&IntPoint::new(-4380, -520)));
        assert_eq!(updates.get(&main.id), None);

        // Moving `top_bar` relative to `left` should NOT move `left` or `main`.
        let updates_top =
            compute_connected_updates(&all, left.id, top_bar.id, IntPoint::new(-2240, -563));
        assert_eq!(updates_top.len(), 1);
        assert_eq!(updates_top.get(&top_bar.id), Some(&IntPoint::new(-2240, -563)));
    }

    #[test]
    fn proportional_crossing_eliminates_dead_zones_on_27_1080p_and_27_1440p() {
        let mon_2k = DisplayInfo {
            id: DisplayId::new(1, 0, 0),
            hardware_key: "2k".into(),
            name: "XG27AQDMGR".into(),
            gdi_name: r"\\.\DISPLAY1".into(),
            is_built_in: false,
            is_main: true,
            is_mirrored: false,
            bounds: Rect::new(0.0, 0.0, 2560.0, 1440.0),
            dpi_scale: 1.0,
            is_simulated: false,
        };
        let mon_1080p = DisplayInfo {
            id: DisplayId::new(1, 0, 1),
            hardware_key: "1080p".into(),
            name: "C27G4Z".into(),
            gdi_name: r"\\.\DISPLAY2".into(),
            is_built_in: false,
            is_main: false,
            is_mirrored: false,
            bounds: Rect::new(-1920.0, 157.0, 1920.0, 1080.0),
            dpi_scale: 1.0,
            is_simulated: false,
        };

        let mut cfg = CrossingConfig::default();
        // 1080p sits to the Left of 2K, both 27" flush top-to-bottom (0%..100%)
        cfg.set_for_pair("2k", "1080p", SeamMapping::full_edge(RelativeEdge::Left));
        let engine = CrossingEngine::from_config(vec![mon_2k.clone(), mon_1080p.clone()], &cfg);

        // Bottom-left dead wall of 2K monitor (near taskbar, y=1400 > 1237):
        // Normally Windows blocks this! Engine must cross cleanly to ~97.3% down on 1080p.
        let (dst, pt) = engine
            .resolve_crossing(mon_2k.id, IntPoint::new(-3, 1400))
            .expect("must cross from 2K bottom dead zone to 1080p");
        assert_eq!(dst, mon_1080p.id);
        assert_eq!(pt.x, -3);
        let expected_y = 157.0 + (1400.0 / 1439.0) * 1079.0;
        assert!((pt.y as f64 - expected_y).abs() <= 1.0);

        // Top-left dead wall of 2K monitor (y=20 < 157):
        let (dst_top, pt_top) = engine
            .resolve_crossing(mon_2k.id, IntPoint::new(-2, 20))
            .expect("must cross from 2K top dead zone to 1080p");
        assert_eq!(dst_top, mon_1080p.id);
        assert_eq!(pt_top.x, -2);
        let expected_top_y = 157.0 + (20.0 / 1439.0) * 1079.0;
        assert!((pt_top.y as f64 - expected_top_y).abs() <= 1.0);

        // Round-trip back from 1080p bottom-right to 2K bottom-left:
        let (back_dst, back_pt) = engine
            .resolve_crossing(mon_1080p.id, IntPoint::new(2, pt.y))
            .expect("must cross back to 2K");
        assert_eq!(back_dst, mon_2k.id);
        assert_eq!(back_pt.x, 2);
        assert!((back_pt.y - 1400).abs() <= 2);
    }

    #[test]
    fn two_point_calibration_derives_unequal_physical_scale_and_offset() {
        // Suppose reference is 27" and target is a smaller screen sitting in the lower half
        // of reference: ref 50% -> target 0%, ref 100% -> target 100% => slope = 2.0, intercept = -1.0
        let mut cal = TwoPointCalibration::new();
        assert_eq!(cal.step_number(), 1);
        assert_eq!(cal.record_click(RelativeEdge::Left, 0.55, 0.10), Ok(None));
        assert_eq!(cal.step_number(), 2);
        let mapping = cal
            .record_click(RelativeEdge::Left, 0.95, 0.90)
            .expect("valid second click")
            .expect("completed mapping");
        assert!((mapping.slope - 2.0).abs() < 1e-6);
        assert!((mapping.intercept - (-1.0)).abs() < 1e-6);

        // Above the smaller screen's physical top (ref 20%) -> does not cross
        assert_eq!(mapping.map_ref_to_target(0.20), None);
        // Middle of smaller screen (ref 75%) -> target 50%
        assert!((mapping.map_ref_to_target(0.75).unwrap() - 0.50).abs() < 1e-6);
        // Inverse: target 50% -> ref 75%
        assert!((mapping.map_target_to_ref(0.50).unwrap() - 0.75).abs() < 1e-6);
    }
}
