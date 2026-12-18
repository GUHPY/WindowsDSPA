#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use windows_dspa::platform::WinDisplayManager;
use windows_dspa::ui::run_gui;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() {
    // Enable Per-Monitor DPI v2 before creating any window so overlay geometry
    // matches Windows SetDisplayConfig physical desktop pixels 1:1.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list" || a == "-l") {
        let mgr = WinDisplayManager::new();
        match mgr.fetch_physical_displays() {
            Ok(displays) => {
                for d in displays {
                    println!(
                        "{} [{}] {}x{} at ({}, {}) scale={:.0}% built_in={} main={} mirrored={} key={}",
                        d.name,
                        d.gdi_name,
                        d.bounds.width as i32,
                        d.bounds.height as i32,
                        d.bounds.x as i32,
                        d.bounds.y as i32,
                        d.dpi_scale * 100.0,
                        d.is_built_in,
                        d.is_main,
                        d.is_mirrored,
                        d.hardware_key,
                    );
                }
            }
            Err(e) => {
                eprintln!("Error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let start_minimized = args.iter().any(|a| a == "--minimized" || a == "-m");

    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    if let Err(e) = run_gui(start_minimized) {
        eprintln!("WindowsDSPA failed to start: {e}");
        if com_ok {
            unsafe { CoUninitialize() };
        }
        std::process::exit(1);
    }
    if com_ok {
        unsafe { CoUninitialize() };
    }
}
