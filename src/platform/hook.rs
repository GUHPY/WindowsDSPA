use crate::core::{CrossingConfig, CrossingEngine, DisplayId, DisplayInfo, IntPoint};
use std::cell::RefCell;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetClipCursor, GetCursorPos, GetSystemMetrics, HHOOK, LLMHF_INJECTED,
    LLMHF_LOWER_IL_INJECTED, MSLLHOOKSTRUCT, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetCursorPos, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_MOUSE_LL, WM_MOUSEMOVE,
};

struct HookState {
    hhook: Option<HHOOK>,
    engine: CrossingEngine,
    last_display: Option<DisplayId>,
    paused: bool,
}

impl Default for HookState {
    fn default() -> Self {
        Self {
            hhook: None,
            engine: CrossingEngine {
                displays: Vec::new(),
                links: Vec::new(),
            },
            last_display: None,
            paused: false,
        }
    }
}

thread_local! {
    static HOOK: RefCell<HookState> = RefCell::new(HookState::default());
}

/// Synchronize the low-level mouse hook with the current displays and crossing config.
/// Automatically installs or uninstalls `WH_MOUSE_LL` so there is zero hook overhead
/// when Seamless Crossing is disabled or no seams are configured.
pub fn sync_crossing_hook(displays: &[DisplayInfo], config: &CrossingConfig, paused: bool) {
    let engine = CrossingEngine::from_config(displays.to_vec(), config);
    let should_install = config.enabled && !engine.links.is_empty();

    let mut cur = POINT::default();
    let cur_disp = unsafe { GetCursorPos(&mut cur).is_ok() }
        .then(|| engine.display_at(IntPoint::new(cur.x, cur.y)))
        .flatten();

    let action = HOOK.with(|cell| {
        let mut st = cell.borrow_mut();
        st.engine = engine;
        st.paused = paused;
        if cur_disp.is_some() {
            st.last_display = cur_disp;
        }
        match (should_install, st.hhook) {
            (true, None) => Some(true),
            (false, Some(h)) => {
                st.hhook = None;
                st.last_display = None;
                unsafe {
                    let _ = UnhookWindowsHookEx(h);
                }
                None
            }
            _ => None,
        }
    });

    if action == Some(true)
        && let Ok(h) = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0) }
    {
        HOOK.with(|cell| {
            cell.borrow_mut().hhook = Some(h);
        });
    }
}

pub fn set_crossing_paused(paused: bool) {
    HOOK.with(|cell| {
        let mut st = cell.borrow_mut();
        st.paused = paused;
        if !paused {
            let mut cur = POINT::default();
            if unsafe { GetCursorPos(&mut cur).is_ok() } {
                st.last_display = st.engine.display_at(IntPoint::new(cur.x, cur.y));
            }
        }
    });
}

pub fn uninstall_crossing_hook() {
    let existing = HOOK.with(|cell| {
        let mut st = cell.borrow_mut();
        st.last_display = None;
        st.hhook.take()
    });
    if let Some(h) = existing {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

fn cursor_clipped_away_from(target: IntPoint) -> bool {
    let mut clip = RECT::default();
    if unsafe { GetClipCursor(&mut clip) }.is_err() {
        return false;
    }
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };

    // Only treat as an intentional game/app cursor lock if the clip rect is strictly
    // smaller than the full virtual desktop and excludes our destination pixel.
    let is_restricted = clip.left > vx
        || clip.top > vy
        || clip.right < vx + vw
        || clip.bottom < vy + vh;
    if !is_restricted {
        return false;
    }
    target.x < clip.left || target.x >= clip.right || target.y < clip.top || target.y >= clip.bottom
}

unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code < 0 || wparam.0 as u32 != WM_MOUSEMOVE {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }

    let msll = unsafe { *(lparam.0 as *const MSLLHOOKSTRUCT) };
    if (msll.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED)) != 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }

    let cand = IntPoint::new(msll.pt.x, msll.pt.y);

    let warp_target = HOOK.with(|cell| {
        let Ok(mut st) = cell.try_borrow_mut() else {
            return None;
        };
        if st.paused || st.engine.links.is_empty() {
            return None;
        }
        let Some(prev) = st.last_display else {
            st.last_display = st.engine.display_at(cand);
            return None;
        };

        if let Some((dst_id, target_pt)) = st.engine.resolve_crossing(prev, cand) {
            if cursor_clipped_away_from(target_pt) {
                return None;
            }
            st.last_display = Some(dst_id);
            return Some(target_pt);
        }

        if let Some(cur_id) = st.engine.display_at(cand) {
            st.last_display = Some(cur_id);
        }
        None
    });

    if let Some(target) = warp_target {
        unsafe {
            let _ = SetCursorPos(target.x, target.y);
            // Retry once if Windows mixed-DPI cursor scaling shifted the initial hop.
            let mut actual = POINT::default();
            if GetCursorPos(&mut actual).is_ok()
                && ((actual.x - target.x).abs() > 2 || (actual.y - target.y).abs() > 2)
            {
                let _ = SetCursorPos(target.x, target.y);
            }
        }
        return LRESULT(1);
    }

    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
