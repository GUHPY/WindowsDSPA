use crate::core::{
    AlignmentGeometry, CrossingConfig, DisplayId, DisplayInfo, EdgeCalibration, EdgeHit,
    SeamMapping, TwoPointCalibration, rects_touch,
};
use crate::platform::autostart::{is_autostart_enabled, set_autostart_enabled};
use crate::platform::hook::{set_crossing_paused, sync_crossing_hook, uninstall_crossing_hook};
use crate::platform::{WinDisplayManager, is_system_dark_mode};
use crate::ui::d2d::{
    D2DContext, Theme, UiRect, WEIGHT_BOLD, WEIGHT_MEDIUM, WEIGHT_NORMAL, WEIGHT_SEMIBOLD,
    draw_line, draw_text, draw_toggle_switch, fill_circle, fill_rounded_rect, stroke_rounded_rect,
    with_alpha,
};
use crate::ui::icons::Icon;
use crate::ui::overlay::{OverlayWindow, local_point_from_lparam};
use std::cell::RefCell;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1HwndRenderTarget;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow, PAINTSTRUCT, ScreenToClient,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RIGHT,
    VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetClientRect, GetCursorPos, GetMessageW, HICON, HTCAPTION, HTCLIENT,
    HWND_TOPMOST, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_CROSS, IDC_HAND, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTCOLOR, LoadCursorW, LoadIconW, LoadImageW, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOZORDER, SWP_SHOWWINDOW, SendMessageW, SetCursor, SetCursorPos,
    SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
    WM_ACTIVATEAPP, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCHITTEST, WM_PAINT, WM_SETCURSOR, WM_SETICON, WM_SETTINGCHANGE, WM_SIZE, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_POPUP, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

const MAIN_CLASS: PCWSTR = w!("WindowsDSPAMainWindow");
const OVERLAY_CLASS: PCWSTR = w!("WindowsDSPAOverlayWindow");
// Win32 MAKEINTRESOURCEW(1) matching `set_icon_with_id("assets/icon.ico", "1")` in build.rs.
const APP_ICON_ID: PCWSTR = PCWSTR(std::ptr::without_provenance(1));
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_WAKEUP: u32 = WM_APP + 101;

const BASE_W: f32 = 424.0;
const BASE_H: f32 = 422.0;
const HEADER_H: f32 = 76.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitAction {
    Minimize,
    CloseOrHide,
    NextPair,
    SwapPair,
    ClearSeam,
    MatchFullEdge,
    CalibrateTwoPoint,
    ToggleSeamless,
    ToggleAutostart,
    EndProcess,
}

#[derive(Debug, Clone, Copy)]
struct ButtonRegion {
    action: HitAction,
    rect: UiRect,
    enabled: bool,
}

struct AppState {
    d2d: D2DContext,
    hinstance: HINSTANCE,
    main_hwnd: HWND,
    main_rt: Option<ID2D1HwndRenderTarget>,
    dpi: u32,
    theme: Theme,

    display_manager: WinDisplayManager,
    displays: Vec<DisplayInfo>,
    ref_id: Option<DisplayId>,
    target_id: Option<DisplayId>,
    crossing: CrossingConfig,
    autostart: bool,
    status_message: String,
    error_message: Option<String>,

    // Main window interaction state
    buttons: Vec<ButtonRegion>,
    hovered: Option<HitAction>,
    pressed: Option<HitAction>,
    tracking_main_leave: bool,

    // Active 2-point overlay state
    edge_calibration: Option<EdgeCalibration>,
    two_point: TwoPointCalibration,
    overlays: Vec<OverlayWindow>,
    saved_cursor_pos: Option<POINT>,
    scroll_remainder: f64,
    tracking_overlay_leave: bool,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

impl AppState {
    fn new(d2d: D2DContext, hinstance: HINSTANCE) -> Self {
        let crossing = CrossingConfig::load_default();
        let autostart = is_autostart_enabled();
        let mut state = Self {
            d2d,
            hinstance,
            main_hwnd: HWND::default(),
            main_rt: None,
            dpi: 96,
            theme: Theme::for_mode(is_system_dark_mode()),
            display_manager: WinDisplayManager::new(),
            displays: Vec::new(),
            ref_id: None,
            target_id: None,
            crossing,
            autostart,
            status_message: String::new(),
            error_message: None,
            buttons: Vec::new(),
            hovered: None,
            pressed: None,
            tracking_main_leave: false,
            edge_calibration: None,
            two_point: TwoPointCalibration::new(),
            overlays: Vec::new(),
            saved_cursor_pos: None,
            scroll_remainder: 0.0,
            tracking_overlay_leave: false,
        };
        state.refresh_displays();
        state.sync_hook();
        state
    }

    fn sync_hook(&self) {
        sync_crossing_hook(
            &self.displays,
            &self.crossing,
            self.edge_calibration.is_some(),
        );
    }

    fn save_crossing_config(&mut self) {
        self.error_message = self
            .crossing
            .save(CrossingConfig::default_storage_path())
            .err()
            .map(|e| format!("Could not save settings. {e}"));
        self.sync_hook();
    }

    fn extended_displays(&self) -> Vec<&DisplayInfo> {
        self.displays.iter().filter(|d| !d.is_mirrored).collect()
    }

    fn reference_display(&self) -> Option<&DisplayInfo> {
        let id = self.ref_id?;
        self.displays.iter().find(|d| d.id == id && !d.is_mirrored)
    }

    fn target_display(&self) -> Option<&DisplayInfo> {
        let id = self.target_id?;
        self.displays.iter().find(|d| d.id == id && !d.is_mirrored)
    }

    fn current_pair_seam(&self) -> Option<SeamMapping> {
        let a = self.reference_display()?;
        let b = self.target_display()?;
        self.crossing.get_for_pair(&a.hardware_key, &b.hardware_key)
    }

    fn active_seam_count(&self) -> usize {
        self.crossing
            .seams
            .values()
            .filter(|s| {
                self.displays
                    .iter()
                    .any(|d| !d.is_mirrored && d.hardware_key == s.ref_key)
                    && self
                        .displays
                        .iter()
                        .any(|d| !d.is_mirrored && d.hardware_key == s.target_key)
            })
            .count()
    }

    fn is_crossing_active(&self) -> bool {
        self.crossing.enabled && self.active_seam_count() > 0
    }

    fn refresh_displays(&mut self) {
        match self.display_manager.fetch_physical_displays() {
            Ok(live) => {
                let changed = live != self.displays;
                if changed {
                    self.status_message.clear();
                }
                self.displays = live;
                self.reconcile_selected_pair();
                if changed {
                    self.sync_hook();
                }
            }
            Err(e) => {
                self.error_message = Some(e.to_string());
            }
        }
    }

    fn reconcile_selected_pair(&mut self) {
        let extended: Vec<DisplayId> = self
            .displays
            .iter()
            .filter(|d| !d.is_mirrored)
            .map(|d| d.id)
            .collect();

        if extended.len() < 2 {
            self.ref_id = extended.first().copied();
            self.target_id = None;
            return;
        }

        let valid_existing = matches!((self.ref_id, self.target_id),
            (Some(r), Some(t)) if r != t && extended.contains(&r) && extended.contains(&t)
        );
        if valid_existing {
            return;
        }

        let ref_display = self
            .displays
            .iter()
            .find(|d| !d.is_mirrored && d.is_built_in)
            .or_else(|| self.displays.iter().find(|d| !d.is_mirrored && d.is_main))
            .or_else(|| self.displays.iter().find(|d| !d.is_mirrored));

        self.ref_id = ref_display.map(|d| d.id);
        let ref_bounds = ref_display.map(|d| d.bounds);
        self.target_id = self
            .displays
            .iter()
            .filter(|d| !d.is_mirrored && Some(d.id) != self.ref_id)
            .min_by(|a, b| {
                let a_touch = ref_bounds.is_some_and(|rb| rects_touch(rb, a.bounds));
                let b_touch = ref_bounds.is_some_and(|rb| rects_touch(rb, b.bounds));
                b_touch.cmp(&a_touch).then_with(|| {
                    let dist = |d: &DisplayInfo| {
                        ref_bounds.map_or(0.0, |rb| {
                            (d.bounds.mid_x() - rb.mid_x()).hypot(d.bounds.mid_y() - rb.mid_y())
                        })
                    };
                    dist(a).total_cmp(&dist(b))
                })
            })
            .map(|d| d.id);
    }

    fn swap_pair(&mut self) {
        if let (Some(r), Some(t)) = (self.ref_id, self.target_id) {
            self.ref_id = Some(t);
            self.target_id = Some(r);
            self.error_message = None;
        }
    }

    fn cycle_next_pair(&mut self) {
        let ids: Vec<DisplayId> = self
            .displays
            .iter()
            .filter(|d| !d.is_mirrored)
            .map(|d| d.id)
            .collect();
        if ids.len() < 3 {
            return;
        }
        let mut pairs = Vec::new();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                pairs.push((ids[i], ids[j]));
            }
        }
        let current_idx = pairs
            .iter()
            .position(|&(a, b)| {
                (Some(a) == self.ref_id && Some(b) == self.target_id)
                    || (Some(b) == self.ref_id && Some(a) == self.target_id)
            })
            .unwrap_or(0);
        let (next_r, next_t) = pairs[(current_idx + 1) % pairs.len()];
        self.ref_id = Some(next_r);
        self.target_id = Some(next_t);
        self.status_message.clear();
        self.error_message = None;
    }

    fn match_full_edge(&mut self) {
        let (Some(a), Some(b)) = (
            self.reference_display().cloned(),
            self.target_display().cloned(),
        ) else {
            return;
        };
        let inferred_edge = AlignmentGeometry::infer_spec(&a, &b).edge;
        self.crossing.set_for_pair(
            &a.hardware_key,
            &b.hardware_key,
            SeamMapping::full_edge(inferred_edge),
        );
        self.crossing.enabled = true;
        self.save_crossing_config();
        self.status_message = "Full-edge crossing is active.".into();
    }

    fn clear_current_seam(&mut self) {
        let (Some(a), Some(b)) = (
            self.reference_display().cloned(),
            self.target_display().cloned(),
        ) else {
            return;
        };
        if self
            .crossing
            .remove_for_pair(&a.hardware_key, &b.hardware_key)
        {
            if self.active_seam_count() == 0 {
                self.crossing.enabled = false;
            }
            self.save_crossing_config();
            self.status_message = "Calibration removed for this pair.".into();
        }
    }

    fn toggle_seamless(&mut self) {
        if !self.crossing.enabled && self.active_seam_count() == 0 {
            self.match_full_edge();
            return;
        }
        self.crossing.enabled = !self.crossing.enabled;
        self.save_crossing_config();
        self.status_message = if self.is_crossing_active() {
            "Proportional crossing is on.".into()
        } else {
            "Proportional crossing is paused.".into()
        };
    }

    fn toggle_autostart(&mut self) {
        let next = !self.autostart;
        match set_autostart_enabled(next) {
            Ok(()) => {
                self.autostart = next;
                self.error_message = None;
                self.status_message = if next {
                    "WindowsDSPA will start with Windows.".into()
                } else {
                    "WindowsDSPA will no longer start with Windows.".into()
                };
            }
            Err(e) => {
                self.error_message = Some(e);
            }
        }
    }

    fn paint_main(&mut self) {
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(self.main_hwnd, &mut rect);
        }
        let w = (rect.right - rect.left).max(1) as f32;
        let h = (rect.bottom - rect.top).max(1) as f32;

        if self.main_rt.is_none() {
            self.main_rt = self
                .d2d
                .create_hwnd_target(self.main_hwnd, w as u32, h as u32)
                .ok();
        }
        let Some(rt) = self.main_rt.as_ref() else {
            return;
        };

        let t = self.theme;
        let idle = self.edge_calibration.is_none();
        let pair = self.reference_display().zip(self.target_display());
        let ready = idle && pair.is_some();
        let active = self.is_crossing_active();
        let mut buttons = Vec::with_capacity(10);
        let mut button = |action, rect, enabled| {
            buttons.push(ButtonRegion {
                action,
                rect,
                enabled,
            });
            enabled && self.hovered == Some(action)
        };
        let mut draw = || -> windows::core::Result<()> {
            let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
            let center = DWRITE_TEXT_ALIGNMENT_CENTER;
            let title = self.d2d.single_line(23., WEIGHT_BOLD, leading)?;
            let name = self.d2d.single_line(14., WEIGHT_SEMIBOLD, leading)?;
            let body = self.d2d.single_line(14., WEIGHT_MEDIUM, leading)?;
            let label = self.d2d.single_line(14., WEIGHT_MEDIUM, center)?;
            let caption = self.d2d.single_line(12.5, WEIGHT_NORMAL, leading)?;
            let small = self.d2d.single_line(12., WEIGHT_MEDIUM, center)?;
            let message = self.d2d.text_format(
                12.5,
                WEIGHT_NORMAL,
                leading,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let pad = 18.;
            let right = BASE_W - pad;
            let card_w = BASE_W - pad * 2.;
            let inset = pad + 18.;
            let inner = BASE_W - inset * 2.;
            let card = |y, height| {
                let rect = UiRect::new(pad, y, card_w, height);
                fill_rounded_rect(rt, rect, 20., t.surface);
                stroke_rounded_rect(rt, rect.inset(0.5, 0.5), 19.5, 1., t.border);
            };
            let ghost = |rect: UiRect, hovered| {
                if hovered {
                    fill_rounded_rect(rt, rect, rect.h / 2., t.hover);
                    t.text_primary
                } else {
                    t.text_secondary
                }
            };
            let brand = UiRect::new(26., 25., 210., 32.);
            draw_text(rt, "WindowsDSPA", &title, brand, t.text_primary);
            let status = if active { "Active" } else { "Inactive" };
            let badge_x =
                brand.x + self.d2d.measure("WindowsDSPA", &title, brand.w)?.width.ceil() + 10.;
            let badge_w = self.d2d.measure(status, &small, 100.)?.width.ceil() + 30.;
            let badge = UiRect::new(badge_x, 29., badge_w, 24.);
            let ink = if active { t.success } else { t.text_secondary };
            fill_rounded_rect(rt, badge, 12., if active { t.success_bg } else { t.hover });
            fill_circle(rt, badge.x + 12., 41., 3., ink);
            draw_text(
                rt,
                status,
                &small,
                UiRect::new(badge.x + 20., badge.y, badge.w - 30., badge.h),
                ink,
            );

            for (action, icon, x) in [
                (HitAction::Minimize, Icon::Minus, right - 60.),
                (HitAction::CloseOrHide, Icon::Close, right - 28.),
            ] {
                let rect = UiRect::new(x, 27., 28., 28.);
                let color = ghost(rect, button(action, rect, true));
                icon.draw(rt, rect, 18., color);
            }

            let top = HEADER_H;
            card(top, 164.);
            if let Some((a, b)) = pair {
                let swap = UiRect::new(BASE_W / 2. - 16., top + 20., 32., 32.);
                let hot = button(HitAction::SwapPair, swap, idle);
                fill_rounded_rect(rt, swap, 16., if hot { t.hover } else { t.surface });
                stroke_rounded_rect(
                    rt,
                    swap.inset(0.5, 0.5),
                    15.5,
                    1.,
                    if hot { t.border_strong } else { t.border },
                );
                Icon::Swap.draw(
                    rt,
                    swap,
                    16.,
                    if hot {
                        t.text_primary
                    } else {
                        t.text_secondary
                    },
                );
                let col_w = swap.x - inset - 12.;
                for (display, x) in [(a, inset), (b, BASE_W - inset - col_w)] {
                    Icon::Monitor.draw(
                        rt,
                        UiRect::new(x, top + 16., 24., 40.),
                        24.,
                        t.text_secondary,
                    );
                    let text = |dy| UiRect::new(x + 34., top + dy, col_w - 34., 20.);
                    draw_text(rt, &display.name, &name, text(15.), t.text_primary);
                    let resolution = format!(
                        "{} × {}",
                        display.bounds.width as i32, display.bounds.height as i32
                    );
                    draw_text(rt, &resolution, &caption, text(36.), t.text_secondary);
                }

                let seam = self.current_pair_seam();
                let mode = match seam {
                    Some(m) if (m.slope - 1.0).abs() < 0.01 && m.intercept.abs() < 0.01 => {
                        "Full edge · 0–100%".to_owned()
                    }
                    Some(m) => format!("Two points · {:.2}×", m.slope),
                    None => "Not calibrated".to_owned(),
                };
                let mode_w = self.d2d.measure(&mode, &small, 200.)?.width.ceil();
                let chip = UiRect::new(
                    inset,
                    top + 70.,
                    mode_w + if seam.is_some() { 36. } else { 20. },
                    24.,
                );
                fill_rounded_rect(rt, chip, 12., t.hover);
                draw_text(
                    rt,
                    &mode,
                    &small,
                    UiRect::new(chip.x + 10., chip.y, mode_w, chip.h),
                    t.text_secondary,
                );
                if seam.is_some() {
                    let clear = UiRect::new(chip.x + chip.w - 24., chip.y, 24., 24.);
                    let hot = button(HitAction::ClearSeam, clear, ready);
                    Icon::Close.draw(
                        rt,
                        clear,
                        14.,
                        if hot { t.danger } else { t.text_secondary },
                    );
                }
                if self.extended_displays().len() >= 3 {
                    let next = UiRect::new(inset + inner - 88., top + 66., 96., 32.);
                    let color = ghost(next, button(HitAction::NextPair, next, idle));
                    draw_text(
                        rt,
                        "Next pair",
                        &body,
                        UiRect::new(next.x + 10., next.y, 62., next.h),
                        color,
                    );
                    Icon::Next.draw(
                        rt,
                        UiRect::new(next.x + 70., next.y, 16., next.h),
                        16.,
                        color,
                    );
                }
            } else {
                let prompt = if self.displays.iter().any(|d| d.is_mirrored) {
                    "Displays are mirrored"
                } else {
                    "Connect a second display"
                };
                Icon::Monitor.draw(
                    rt,
                    UiRect::new(inset, top + 27., 32., 50.),
                    32.,
                    t.text_secondary,
                );
                draw_text(
                    rt,
                    prompt,
                    &name,
                    UiRect::new(inset + 46., top + 29., inner - 46., 22.),
                    t.text_primary,
                );
                draw_text(
                    rt,
                    "Choose Extend in Windows display settings.",
                    &caption,
                    UiRect::new(inset + 46., top + 53., inner - 46., 20.),
                    t.text_secondary,
                );
            }

            let action_w = (inner - 8.) / 2.;
            let full = UiRect::new(inset, top + 110., action_w, 36.);
            let hot = button(HitAction::MatchFullEdge, full, ready);
            let opacity = if !ready {
                0.52
            } else if hot && self.pressed == Some(HitAction::MatchFullEdge) {
                0.84
            } else if hot {
                0.91
            } else {
                1.
            };
            fill_rounded_rect(rt, full, 18., with_alpha(t.text_primary, opacity));
            draw_text(rt, "Match full edge", &label, full, t.bg);
            let calibrate = UiRect::new(full.x + full.w + 8., full.y, action_w, full.h);
            let hot = button(HitAction::CalibrateTwoPoint, calibrate, ready);
            fill_rounded_rect(
                rt,
                calibrate,
                18.,
                if hot || !ready { t.hover } else { t.surface },
            );
            stroke_rounded_rect(rt, calibrate.inset(0.5, 0.5), 17.5, 1., t.border);
            draw_text(
                rt,
                "Calibrate two points",
                &label,
                calibrate,
                if ready { t.text_primary } else { t.text_muted },
            );

            let settings = top + 164. + 12.;
            let row_h = 52.;
            card(settings, row_h * 2.);
            for (y, action, text, on, enabled) in [
                (
                    settings,
                    HitAction::ToggleSeamless,
                    "Proportional crossing",
                    active,
                    ready,
                ),
                (
                    settings + row_h,
                    HitAction::ToggleAutostart,
                    "Start with Windows",
                    self.autostart,
                    idle,
                ),
            ] {
                let row = UiRect::new(pad, y, card_w, row_h);
                let hot = button(action, row, enabled);
                draw_text(
                    rt,
                    text,
                    &body,
                    UiRect::new(inset, y, inner - 54., row_h),
                    if enabled {
                        t.text_primary
                    } else {
                        t.text_muted
                    },
                );
                let switch = UiRect::new(inset + inner - 42., y + (row_h - 24.) / 2., 42., 24.);
                draw_toggle_switch(rt, switch, on, hot, enabled, t);
            }
            let divider = settings + row_h + 0.5;
            draw_line(rt, inset, divider, inset + inner, divider, 1., t.border);

            let footer_y = settings + 2. * row_h + 12.;
            let quit = UiRect::new(right - 68., footer_y + 4., 68., 32.);
            if button(HitAction::EndProcess, quit, true) {
                fill_rounded_rect(rt, quit, 16., with_alpha(t.danger, 0.1));
            }
            draw_text(rt, "Quit", &label, quit, t.danger);
            let footer = self.error_message.as_deref().unwrap_or_else(|| {
                if !self.status_message.is_empty() {
                    &self.status_message
                } else if active {
                    "Closing this window keeps WindowsDSPA running."
                } else {
                    "Closing this window quits WindowsDSPA."
                }
            });
            draw_text(
                rt,
                footer,
                &message,
                UiRect::new(26., footer_y, quit.x - 30., 40.),
                if self.error_message.is_some() {
                    t.danger
                } else {
                    t.text_secondary
                },
            );
            Ok(())
        };

        unsafe {
            rt.SetDpi(self.dpi as f32, self.dpi as f32);
            rt.BeginDraw();
            rt.Clear(Some(&t.bg));
        }
        if let Err(e) = draw() {
            eprintln!("WindowsDSPA: {e}");
        }

        let end_res = unsafe { rt.EndDraw(None, None) };
        if end_res.is_err() {
            self.main_rt = None;
        }
        self.buttons = buttons;
    }

    fn hit_test_main(&self, px: f32, py: f32) -> Option<HitAction> {
        hit_test(&self.buttons, self.dpi, px, py)
    }
}

fn hit_test(buttons: &[ButtonRegion], dpi: u32, px: f32, py: f32) -> Option<HitAction> {
    let scale = dpi as f32 / 96.;
    buttons
        .iter()
        .find(|b| b.enabled && b.rect.contains(px / scale, py / scale))
        .map(|b| b.action)
}

pub fn run_gui(start_minimized: bool) -> Result<(), Box<dyn std::error::Error>> {
    // Single-instance check: if WindowsDSPA is already running (e.g. hidden in background),
    // wake and focus the existing window instead of spawning a second hook.
    if let Ok(existing) = unsafe { FindWindowW(MAIN_CLASS, None) }
        && !existing.0.is_null()
    {
        if !start_minimized {
            unsafe {
                let _ = PostMessageW(Some(existing), WM_WAKEUP, WPARAM(0), LPARAM(0));
            }
        }
        return Ok(());
    }

    let d2d = D2DContext::new()?;
    let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();

    register_window_classes(hinstance)?;

    APP.with(|cell| {
        *cell.borrow_mut() = Some(AppState::new(d2d, hinstance));
    });

    // Compute centered position on primary monitor work area
    let hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let init_dpi = if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        .is_ok()
        && dpi_x > 0
    {
        dpi_x
    } else {
        96
    };
    let scale = init_dpi as f32 / 96.0;
    let win_w = (BASE_W * scale).round() as i32;
    let win_h = (BASE_H * scale).round() as i32;

    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (init_x, init_y) = if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
        let rc = mi.rcWork;
        (
            rc.left + ((rc.right - rc.left) - win_w) / 2,
            rc.top + ((rc.bottom - rc.top) - win_h) / 2,
        )
    } else {
        (200, 200)
    };

    // Frameless WS_POPUP window (no native Windows topbar)
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            MAIN_CLASS,
            w!("WindowsDSPA"),
            WS_POPUP | WS_MINIMIZEBOX,
            init_x,
            init_y,
            win_w,
            win_h,
            None,
            None,
            Some(hinstance),
            None,
        )?
    };
    apply_window_icons(hwnd, hinstance);

    let dpi = get_window_dpi(hwnd);
    let theme = Theme::for_mode(is_system_dark_mode());
    apply_frameless_dwm(hwnd, theme);

    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.main_hwnd = hwnd;
            app.dpi = dpi;
            app.theme = theme;
        }
    });

    let should_start_hidden = start_minimized
        && APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|a| a.is_crossing_active())
        });

    if !should_start_hidden {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    uninstall_crossing_hook();
    APP.with(|cell| {
        *cell.borrow_mut() = None;
    });
    Ok(())
}

fn register_window_classes(hinstance: HINSTANCE) -> windows::core::Result<()> {
    let app_icon = unsafe {
        LoadIconW(Some(hinstance), APP_ICON_ID)
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    };
    let main_wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(main_wnd_proc),
        hInstance: hinstance,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        hIcon: app_icon,
        lpszClassName: MAIN_CLASS,
        ..Default::default()
    };
    let overlay_wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(overlay_wnd_proc),
        hInstance: hinstance,
        hCursor: unsafe { LoadCursorW(None, IDC_CROSS)? },
        lpszClassName: OVERLAY_CLASS,
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&main_wc);
        RegisterClassW(&overlay_wc);
    }
    Ok(())
}

fn apply_window_icons(hwnd: HWND, hinstance: HINSTANCE) {
    unsafe {
        if let Ok(big) = LoadImageW(Some(hinstance), APP_ICON_ID, IMAGE_ICON, 48, 48, LR_DEFAULTCOLOR) {
            let icon = HICON(big.0);
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
        }
        if let Ok(small) = LoadImageW(Some(hinstance), APP_ICON_ID, IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR) {
            let icon = HICON(small.0);
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(icon.0 as isize)));
        }
    }
}

fn get_window_dpi(hwnd: HWND) -> u32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi > 0 {
        return dpi;
    }
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut x = 96u32;
    let mut y = 96u32;
    if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_ok() && x > 0 {
        x
    } else {
        96
    }
}

fn apply_frameless_dwm(hwnd: HWND, theme: Theme) {
    let pref: i32 = DWMWCP_ROUND.0;
    let border = theme.dwm_border_rgb();
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&pref as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

fn resize_main_for_dpi(hwnd: HWND, dpi: u32, suggested_rect: Option<RECT>) {
    let scale = dpi as f32 / 96.0;
    let w = (BASE_W * scale).round() as i32;
    let h = (BASE_H * scale).round() as i32;
    unsafe {
        if let Some(sr) = suggested_rect {
            let _ = SetWindowPos(
                hwnd,
                None,
                sr.left,
                sr.top,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        } else {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                w,
                h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn invalidate_all_windows() {
    let hwnds: Vec<HWND> = APP.with(|cell| {
        let borrow = cell.borrow();
        let Some(app) = borrow.as_ref() else {
            return Vec::new();
        };
        let mut out = vec![app.main_hwnd];
        for ov in &app.overlays {
            out.push(ov.hwnd);
        }
        out
    });
    for hwnd in hwnds {
        if !hwnd.0.is_null() {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

fn start_two_point_overlays() {
    set_crossing_paused(true);

    let setup = APP.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let app = borrow.as_mut()?;
        if app.edge_calibration.is_some() {
            return None;
        }
        app.refresh_displays();
        let a = app.reference_display()?.clone();
        let b = app.target_display()?.clone();
        app.error_message = None;
        let mut cal = EdgeCalibration::new(b.bounds.size());
        cal.reference_anchor = TwoPointCalibration::FIRST_DEFAULT_ANCHOR;
        app.edge_calibration = Some(cal);
        app.two_point = TwoPointCalibration::new();
        app.scroll_remainder = 0.0;
        Some((app.hinstance, a, b))
    });

    let Some((hinstance, ref_disp, target_disp)) = setup else {
        set_crossing_paused(false);
        invalidate_all_windows();
        return;
    };

    let mut cur = POINT::default();
    let saved_cursor = unsafe { GetCursorPos(&mut cur).is_ok() }.then_some(cur);

    let create_one = |disp: &DisplayInfo| -> Option<HWND> {
        let b = disp.bounds;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                OVERLAY_CLASS,
                w!("WindowsDSPA Overlay"),
                WS_POPUP | WS_VISIBLE,
                b.x.round() as i32,
                b.y.round() as i32,
                b.width.round() as i32,
                b.height.round() as i32,
                None,
                None,
                Some(hinstance),
                None,
            )
            .ok()?
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                b.x.round() as i32,
                b.y.round() as i32,
                b.width.round() as i32,
                b.height.round() as i32,
                SWP_SHOWWINDOW,
            );
        }
        Some(hwnd)
    };

    let ref_hwnd = create_one(&ref_disp);
    let target_hwnd = create_one(&target_disp);

    let (Some(ref_hwnd), Some(target_hwnd)) = (ref_hwnd, target_hwnd) else {
        if let Some(h) = ref_hwnd {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
        if let Some(h) = target_hwnd {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
        APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().as_mut() {
                app.edge_calibration = None;
                app.error_message = Some("Could not open the calibration screens.".into());
            }
        });
        set_crossing_paused(false);
        invalidate_all_windows();
        return;
    };

    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.saved_cursor_pos = saved_cursor;
            app.tracking_overlay_leave = false;
            app.overlays = vec![
                OverlayWindow::new(ref_hwnd, true, ref_disp),
                OverlayWindow::new(target_hwnd, false, target_disp.clone()),
            ];
        }
    });

    unsafe {
        let _ = SetForegroundWindow(target_hwnd);
        let _ = SetFocus(Some(target_hwnd));
        let _ = SetCursorPos(
            target_disp.bounds.mid_x().round() as i32,
            target_disp.bounds.mid_y().round() as i32,
        );
    }

    invalidate_all_windows();
}

fn close_calibration_overlays(restore_cursor: bool) {
    let (hwnds, cursor_to_restore, main_hwnd) = APP.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(app) = borrow.as_mut() else {
            return (Vec::new(), None, HWND::default());
        };
        let hwnds: Vec<HWND> = app.overlays.drain(..).map(|o| o.hwnd).collect();
        app.edge_calibration = None;
        app.scroll_remainder = 0.0;
        app.tracking_overlay_leave = false;
        let saved = app.saved_cursor_pos.take();
        (
            hwnds,
            if restore_cursor { saved } else { None },
            app.main_hwnd,
        )
    });

    for h in hwnds {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    if let Some(pt) = cursor_to_restore {
        unsafe {
            let _ = SetCursorPos(pt.x, pt.y);
        }
    }
    set_crossing_paused(false);
    if !main_hwnd.0.is_null() {
        unsafe {
            let _ = SetForegroundWindow(main_hwnd);
            let _ = InvalidateRect(Some(main_hwnd), None, false);
        }
    }
}

fn terminate_process_cleanly(hwnd: HWND) {
    close_calibration_overlays(true);
    uninstall_crossing_hook();
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn execute_main_action(hwnd: HWND, action: HitAction) {
    match action {
        HitAction::Minimize => {
            unsafe {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            return;
        }
        HitAction::CloseOrHide => {
            let keep_running = APP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .is_some_and(|a| a.is_crossing_active())
            });
            if keep_running {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            } else {
                terminate_process_cleanly(hwnd);
            }
            return;
        }
        HitAction::EndProcess => {
            terminate_process_cleanly(hwnd);
            return;
        }
        HitAction::CalibrateTwoPoint => {
            start_two_point_overlays();
            return;
        }
        HitAction::MatchFullEdge => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.match_full_edge();
                }
            });
        }
        HitAction::ClearSeam => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.clear_current_seam();
                }
            });
        }
        HitAction::ToggleSeamless => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.toggle_seamless();
                }
            });
        }
        HitAction::ToggleAutostart => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.toggle_autostart();
                }
            });
        }
        HitAction::SwapPair => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.swap_pair();
                }
            });
        }
        HitAction::NextPair => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.cycle_next_pair();
                }
            });
        }
    }
    invalidate_all_windows();
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_WAKEUP => {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let is_drag_area = APP.with(|cell| {
                let borrow = cell.borrow();
                let Some(app) = borrow.as_ref() else {
                    return false;
                };
                let scale = app.dpi as f32 / 96.0;
                let hdr_px = HEADER_H * scale;
                (pt.y as f32) < hdr_px && app.hit_test_main(pt.x as f32, pt.y as f32).is_none()
            });
            if is_drag_area {
                LRESULT(HTCAPTION as isize)
            } else {
                LRESULT(HTCLIENT as isize)
            }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
            }
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.paint_main();
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.main_rt = None;
                }
            });
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            let suggested = unsafe { *(lparam.0 as *const RECT) };
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.dpi = new_dpi;
                    app.main_rt = None;
                }
            });
            resize_main_for_dpi(hwnd, new_dpi, Some(suggested));
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let theme = Theme::for_mode(is_system_dark_mode());
            apply_frameless_dwm(hwnd, theme);
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.theme = theme;
                }
            });
            invalidate_all_windows();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            let was_calibrating = APP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .is_some_and(|app| app.edge_calibration.is_some())
            });
            if was_calibrating {
                close_calibration_overlays(true);
            }
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.refresh_displays();
                    if was_calibrating {
                        app.error_message = Some("Displays changed. Restart calibration.".into());
                    }
                }
            });
            invalidate_all_windows();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let pt = local_point_from_lparam(lparam.0);
            let (changed, need_track) = APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(app) = borrow.as_mut() else {
                    return (false, false);
                };
                let hit = app.hit_test_main(pt.x as f32, pt.y as f32);
                let changed = hit != app.hovered;
                app.hovered = hit;
                let need_track = !app.tracking_main_leave;
                if need_track {
                    app.tracking_main_leave = true;
                }
                (changed, need_track)
            });
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
            if changed {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.tracking_main_leave = false;
                    app.hovered = None;
                    app.pressed = None;
                }
            });
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let hovering_btn = APP.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .is_some_and(|app| app.hovered.is_some())
            });
            if (lparam.0 & 0xFFFF) == HTCLIENT as isize {
                let cursor_id = if hovering_btn { IDC_HAND } else { IDC_ARROW };
                if let Ok(cur) = unsafe { LoadCursorW(None, cursor_id) } {
                    unsafe {
                        SetCursor(Some(cur));
                    }
                    return LRESULT(1);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let pt = local_point_from_lparam(lparam.0);
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.pressed = app.hit_test_main(pt.x as f32, pt.y as f32);
                    if app.pressed.is_some() {
                        unsafe {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pt = local_point_from_lparam(lparam.0);
            let triggered = APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let app = borrow.as_mut()?;
                let hit = app.hit_test_main(pt.x as f32, pt.y as f32);
                let pressed = app.pressed.take();
                if pressed.is_some() && pressed == hit {
                    hit
                } else {
                    None
                }
            });
            if let Some(action) = triggered {
                execute_main_action(hwnd, action);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            execute_main_action(hwnd, HitAction::CloseOrHide);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            if let Ok(cur) = unsafe { LoadCursorW(None, IDC_CROSS) } {
                unsafe {
                    SetCursor(Some(cur));
                }
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
            }
            APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(app) = borrow.as_mut() else {
                    return;
                };
                let Some(session) = app.edge_calibration.as_ref() else {
                    return;
                };
                if let Some(ov) = app.overlays.iter_mut().find(|o| o.hwnd == hwnd) {
                    ov.paint(
                        &app.d2d,
                        session,
                        &app.two_point,
                        app.theme,
                        app.error_message.as_deref(),
                    );
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ACTIVATEAPP => {
            if wparam.0 == 0 {
                close_calibration_overlays(true);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                close_calibration_overlays(true);
                return LRESULT(0);
            }
            let handled = APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(app) = borrow.as_mut() else {
                    return false;
                };
                let Some(session) = app.edge_calibration.as_mut() else {
                    return false;
                };
                match vk {
                    k if k == VK_LEFT.0 || k == VK_UP.0 => {
                        session.move_reference(-1);
                        app.error_message = None;
                        true
                    }
                    k if k == VK_RIGHT.0 || k == VK_DOWN.0 => {
                        session.move_reference(1);
                        app.error_message = None;
                        true
                    }
                    k if k == VK_SPACE.0 => {
                        session.center_reference();
                        app.error_message = None;
                        true
                    }
                    _ => false,
                }
            });
            if handled {
                invalidate_all_windows();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f64;
            let moved = APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(app) = borrow.as_mut() else {
                    return false;
                };
                app.scroll_remainder -= delta / 120.0;
                let steps = app.scroll_remainder.trunc() as i32;
                if steps == 0 {
                    return false;
                }
                app.scroll_remainder -= steps as f64;
                if let Some(session) = app.edge_calibration.as_mut() {
                    session.move_reference(steps);
                    app.error_message = None;
                    true
                } else {
                    false
                }
            });
            if moved {
                invalidate_all_windows();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let pt = local_point_from_lparam(lparam.0);
            let (is_target, need_track) = APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(app) = borrow.as_mut() else {
                    return (false, false);
                };
                let is_target = app
                    .overlays
                    .iter()
                    .any(|o| o.hwnd == hwnd && !o.is_reference);
                if is_target {
                    if let Some(session) = app.edge_calibration.as_mut() {
                        session.hover(Some(pt));
                    }
                    let need_track = !app.tracking_overlay_leave;
                    if need_track {
                        app.tracking_overlay_leave = true;
                    }
                    (true, need_track)
                } else {
                    if let Some(session) = app.edge_calibration.as_mut()
                        && session.pointer.is_some()
                    {
                        session.hover(None);
                    }
                    (false, false)
                }
            });
            if is_target && need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
            invalidate_all_windows();
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    let is_target = app
                        .overlays
                        .iter()
                        .any(|o| o.hwnd == hwnd && !o.is_reference);
                    if is_target {
                        app.tracking_overlay_leave = false;
                        if let Some(session) = app.edge_calibration.as_mut() {
                            session.hover(None);
                        }
                    }
                }
            });
            invalidate_all_windows();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let pt = local_point_from_lparam(lparam.0);
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    let is_target = app
                        .overlays
                        .iter()
                        .any(|o| o.hwnd == hwnd && !o.is_reference);
                    if is_target && let Some(session) = app.edge_calibration.as_mut() {
                        session.press(pt);
                    }
                }
            });
            invalidate_all_windows();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let pt = local_point_from_lparam(lparam.0);
            let confirmed_spec = APP.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let app = borrow.as_mut()?;
                let is_target = app
                    .overlays
                    .iter()
                    .any(|o| o.hwnd == hwnd && !o.is_reference);
                if !is_target {
                    return None;
                }
                let session = app.edge_calibration.as_mut()?;
                if session.release(pt)
                    && let EdgeHit::Edge(spec) = session.hit()
                {
                    Some(spec)
                } else {
                    None
                }
            });

            if let Some(spec) = confirmed_spec {
                let finished = APP.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let Some(app) = borrow.as_mut() else {
                        return false;
                    };
                    match app.two_point.record_click(
                        spec.edge,
                        spec.reference_anchor,
                        spec.target_anchor,
                    ) {
                        Ok(None) => {
                            if let Some(session) = app.edge_calibration.as_mut() {
                                session.reference_anchor = if spec.reference_anchor < 0.5 {
                                    TwoPointCalibration::SECOND_DEFAULT_ANCHOR
                                } else {
                                    TwoPointCalibration::FIRST_DEFAULT_ANCHOR
                                };
                            }
                            app.error_message = None;
                            false
                        }
                        Ok(Some(mapping)) => {
                            if let (Some(a), Some(b)) = (
                                app.reference_display().cloned(),
                                app.target_display().cloned(),
                            ) {
                                app.crossing.set_for_pair(
                                    &a.hardware_key,
                                    &b.hardware_key,
                                    mapping,
                                );
                                app.crossing.enabled = true;
                                app.save_crossing_config();
                                app.status_message =
                                    format!("Calibration active ({:.2}×).", mapping.slope);
                                true
                            } else {
                                false
                            }
                        }
                        Err(_) => {
                            app.error_message =
                                Some("Place point 2 farther from point 1 on the same edge.".into());
                            false
                        }
                    }
                });

                if finished {
                    close_calibration_overlays(false);
                    return LRESULT(0);
                }
            }
            invalidate_all_windows();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_testing_scales_physical_mouse_coordinates_and_skips_disabled_controls() {
        let button = ButtonRegion {
            action: HitAction::SwapPair,
            rect: UiRect::new(196., 96., 32., 32.),
            enabled: true,
        };
        for dpi in [96, 120, 144, 192, 384] {
            let scale = dpi as f32 / 96.;
            let hit = |enabled, x| {
                hit_test(
                    &[ButtonRegion { enabled, ..button }],
                    dpi,
                    x * scale,
                    112. * scale,
                )
            };
            assert_eq!(hit(true, 212.), Some(HitAction::SwapPair));
            assert_eq!(hit(false, 212.), None);
            assert_eq!(hit(true, 229.), None);
        }
    }
}
