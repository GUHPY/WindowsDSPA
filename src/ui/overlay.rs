use crate::core::{
    AlignmentSpec, DisplayInfo, EdgeCalibration, EdgeHit, Point, RelativeEdge, TwoPointCalibration,
};
use crate::ui::d2d::{
    D2DContext, Theme, UiRect, WEIGHT_MEDIUM, WEIGHT_NORMAL, WEIGHT_SEMIBOLD, draw_line, draw_text,
    fill_rounded_rect, stroke_rounded_rect, with_alpha,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::ID2D1HwndRenderTarget;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};

pub struct OverlayWindow {
    pub hwnd: HWND,
    pub is_reference: bool,
    pub display: DisplayInfo,
    pub render_target: Option<ID2D1HwndRenderTarget>,
}

impl OverlayWindow {
    pub fn new(hwnd: HWND, is_reference: bool, display: DisplayInfo) -> Self {
        Self {
            hwnd,
            is_reference,
            display,
            render_target: None,
        }
    }

    pub fn paint(
        &mut self,
        d2d: &D2DContext,
        session: &EdgeCalibration,
        two_point: &TwoPointCalibration,
        theme: Theme,
        error_message: Option<&str>,
    ) {
        let w = self.display.bounds.width.max(1.0) as f32;
        let h = self.display.bounds.height.max(1.0) as f32;
        let scale = self.display.dpi_scale.clamp(1.0, 3.0) as f32;

        if self.render_target.is_none() {
            self.render_target = d2d.create_hwnd_target(self.hwnd, w as u32, h as u32).ok();
        }
        let Some(rt) = self.render_target.as_ref() else {
            return;
        };

        let selection: Option<AlignmentSpec> = match session.hit() {
            EdgeHit::Edge(spec) => Some(spec),
            _ => None,
        };
        let anchor = if self.is_reference {
            session.reference_anchor as f32
        } else {
            selection.map(|s| s.target_anchor as f32).unwrap_or(0.5)
        };
        let locked_edge = two_point.first_point.map(|(e, _, _)| e);
        let horizontal = selection
            .map(|s| s.edge.is_horizontal_arrangement())
            .or_else(|| locked_edge.map(|e| e.is_horizontal_arrangement()));

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&theme.bg));
        }

        // Draw edge selection bands on the target screen
        if !self.is_reference {
            let d = session.band() as f32;
            let bands: [(RelativeEdge, UiRect); 4] = [
                (
                    RelativeEdge::Left,
                    UiRect::new(0.0, d, d, (h - 2.0 * d).max(0.0)),
                ),
                (
                    RelativeEdge::Right,
                    UiRect::new(w - d, d, d, (h - 2.0 * d).max(0.0)),
                ),
                (
                    RelativeEdge::Top,
                    UiRect::new(d, 0.0, (w - 2.0 * d).max(0.0), d),
                ),
                (
                    RelativeEdge::Bottom,
                    UiRect::new(d, h - d, (w - 2.0 * d).max(0.0), d),
                ),
            ];
            let radius = 12.0 * scale;
            let inset = 4.0 * scale;
            for (edge, rect) in bands {
                if let Some(locked) = locked_edge
                    && edge != locked.opposite()
                {
                    continue;
                }
                let active = selection.is_some_and(|s| edge == s.edge.opposite());
                let r = rect.inset(inset, inset);
                fill_rounded_rect(
                    rt,
                    r,
                    radius,
                    if active {
                        with_alpha(theme.text_primary, 0.14)
                    } else {
                        theme.surface
                    },
                );
                stroke_rounded_rect(
                    rt,
                    r,
                    radius,
                    1.0 * scale,
                    if active {
                        theme.text_secondary
                    } else {
                        theme.border_strong
                    },
                );
            }
        }

        let first = two_point
            .first_point
            .map(|(_, r, t)| if self.is_reference { r } else { t } as f32);
        if let (Some(p1_edge), Some(p1_anchor)) = (locked_edge, first) {
            let ok_color = with_alpha(theme.success, 0.72);
            if p1_edge.is_horizontal_arrangement() {
                let y = h * p1_anchor;
                draw_line(rt, 0.0, y, w, y, 2.0 * scale, ok_color);
            } else {
                let x = w * p1_anchor;
                draw_line(rt, x, 0.0, x, h, 2.0 * scale, ok_color);
            }
        }

        // Active glowing guide lines
        let draw_guide = |x0: f32, y0: f32, x1: f32, y1: f32, active: bool| {
            if active {
                draw_line(
                    rt,
                    x0,
                    y0,
                    x1,
                    y1,
                    8.0 * scale,
                    with_alpha(theme.text_primary, 0.14),
                );
            }
            draw_line(
                rt,
                x0,
                y0,
                x1,
                y1,
                2.0 * scale,
                with_alpha(theme.text_primary, if active { 0.98 } else { 0.22 }),
            );
        };

        if self.is_reference || horizontal == Some(true) {
            let y = h * anchor;
            draw_guide(0.0, y, w, y, horizontal != Some(false));
        }
        if self.is_reference || horizontal == Some(false) {
            let x = w * anchor;
            draw_guide(x, 0.0, x, h, horizontal != Some(true));
        }

        let step = two_point.step_number();
        let prompt = if self.is_reference {
            "Line up the guide on the other display with this one."
        } else if selection.is_some() {
            if step == 1 {
                "Click to set the first point."
            } else {
                "Click to set the second point and start crossing."
            }
        } else if session.hit() == EdgeHit::Corner {
            "Move away from the corner to select an edge."
        } else if locked_edge.is_some() {
            "Move to the same edge as the first point."
        } else {
            "Move to the edge closest to the other display."
        };
        let hint = "Scroll or use arrow keys to adjust  ·  Space to center  ·  Esc to cancel";
        let info = if self.is_reference {
            format!("{} · {:.0}%", self.display.name, anchor * 100.)
        } else {
            self.display.name.clone()
        };

        // Guide positions stay in physical pixels. Only the instruction panel uses scaled type.
        let panel = || -> windows::core::Result<()> {
            let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
            let badge =
                d2d.single_line(12. * scale, WEIGHT_MEDIUM, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let caption = d2d.single_line(12.5 * scale, WEIGHT_MEDIUM, leading)?;
            let title = d2d.text_format(
                16. * scale,
                WEIGHT_SEMIBOLD,
                leading,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let note = d2d.text_format(
                12.5 * scale,
                WEIGHT_NORMAL,
                leading,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let pad = 18. * scale;
            let margin = if self.is_reference {
                24. * scale
            } else {
                session.band() as f32 + 12. * scale
            };
            let width = (460. * scale).min((w - 2. * margin).max(w * 0.55));
            let inner = width - 2. * pad;
            let title_h = d2d.measure(prompt, &title, inner)?.height.ceil();
            let hint_h = d2d.measure(hint, &note, inner)?.height.ceil();
            let error_h = match error_message {
                Some(err) => d2d.measure(err, &note, inner)?.height.ceil() + 10. * scale,
                None => 0.,
            };
            let height = 76. * scale + title_h + hint_h + error_h;
            let position = |extent, size, guided: bool| {
                panel_position(extent, size, margin, guided.then_some(anchor), first)
            };
            let card = UiRect::new(
                position(w, width, self.is_reference || horizontal == Some(false)),
                position(h, height, self.is_reference || horizontal == Some(true)),
                width,
                height,
            );
            fill_rounded_rect(rt, card, 24. * scale, theme.surface);
            stroke_rounded_rect(rt, card, 24. * scale, scale, theme.border);
            let x = card.x + pad;
            let step_box = UiRect::new(x, card.y + 14. * scale, 84. * scale, 24. * scale);
            fill_rounded_rect(rt, step_box, step_box.h / 2., theme.hover);
            draw_text(
                rt,
                &format!("Step {step} of 2"),
                &badge,
                step_box,
                theme.text_primary,
            );
            let offset = step_box.w + 10. * scale;
            draw_text(
                rt,
                &info,
                &caption,
                UiRect::new(x + offset, step_box.y, inner - offset, step_box.h),
                theme.text_secondary,
            );
            let title_y = card.y + 50. * scale;
            draw_text(
                rt,
                prompt,
                &title,
                UiRect::new(x, title_y, inner, title_h),
                theme.text_primary,
            );
            let hint_y = title_y + title_h + 10. * scale;
            draw_text(
                rt,
                hint,
                &note,
                UiRect::new(x, hint_y, inner, hint_h),
                theme.text_secondary,
            );
            if let Some(err) = error_message {
                let gap = 10. * scale;
                draw_text(
                    rt,
                    err,
                    &note,
                    UiRect::new(x, hint_y + hint_h + gap, inner, error_h - gap),
                    theme.danger,
                );
            }
            Ok(())
        };
        if let Err(e) = panel() {
            eprintln!("WindowsDSPA calibration: {e}");
        }

        let end_res = unsafe { rt.EndDraw(None, None) };
        if end_res.is_err() {
            self.render_target = None;
        }
    }
}

fn panel_position(
    extent: f32,
    size: f32,
    margin: f32,
    anchor: Option<f32>,
    first: Option<f32>,
) -> f32 {
    let center = ((extent - size) / 2.).max(0.);
    let Some(anchor) = anchor else { return center };
    let start = margin.min(center);
    let end = (extent - size - start).max(start);
    let current = anchor * extent;
    let previous = first.unwrap_or(anchor) * extent;
    // Keep the panel still as the mouse moves, unless a guide would cross it.
    let clearance = |pos: f32, line: f32| (pos - line).max(line - pos - size);
    let free = |pos: f32| clearance(pos, current).min(clearance(pos, previous));
    if free(center) >= 8. {
        return center;
    }
    let between = ((current + previous - size) / 2.).clamp(start, end);
    if free(start).max(free(end)) < 8. && free(between) >= 8. {
        return between;
    }
    if free(start) > free(end) { start } else { end }
}

pub fn local_point_from_lparam(lparam_isize: isize) -> Point {
    let x = (lparam_isize & 0xFFFF) as i16 as f64;
    let y = ((lparam_isize >> 16) & 0xFFFF) as i16 as f64;
    Point::new(x, y)
}

#[cfg(test)]
mod tests {
    use super::panel_position;

    #[test]
    fn calibration_panel_leaves_edge_bands_and_guides_clear() {
        let place = |anchor, first| panel_position(560., 206., 82., anchor, first);
        assert_eq!(place(None, None), 177.);
        assert_eq!(place(Some(0.8), Some(0.2)), 177.);
        assert!(place(Some(0.4), None) > 224.);
        assert!(place(Some(0.6), None) + 206. < 336.);
        assert_eq!(panel_position(100., 110., 20., Some(0.5), None), 0.);
    }
}
