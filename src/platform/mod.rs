pub mod autostart;
pub mod hook;

use crate::core::{ArrangementSnapshot, DisplayId, DisplayInfo, IntPoint, Rect};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SDC_APPLY,
    SDC_SAVE_TO_DATABASE, SDC_USE_SUPPLIED_DISPLAY_CONFIG, SetDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, POINT, POINTL};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::w;

#[derive(Debug, Clone)]
pub enum DisplayError {
    QueryFailed(u32),
    ApplyFailed(u32),
    DisplayNotFound(DisplayId),
    ChangedConfiguration,
    InvalidPrimaryOrigin,
}

impl fmt::Display for DisplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueryFailed(code) => {
                write!(f, "Could not query Windows display configuration (error {code}).")
            }
            Self::ApplyFailed(code) => {
                write!(f, "Windows rejected the display layout (error {code}).")
            }
            Self::DisplayNotFound(id) => {
                write!(f, "Display source {} is no longer active.", id.source_id)
            }
            Self::ChangedConfiguration => {
                write!(f, "Displays changed. The previous layout could not be restored.")
            }
            Self::InvalidPrimaryOrigin => {
                write!(f, "Primary display must remain at origin (0, 0).")
            }
        }
    }
}

impl std::error::Error for DisplayError {}

/// Interfaces with the Windows CCD (Connecting and Configuring Displays) API
/// to enumerate monitors, inspect physical pixel bounds, apply new positions,
/// and maintain an undo stack.
#[derive(Debug, Default)]
pub struct WinDisplayManager {
    undo_stack: Vec<ArrangementSnapshot>,
}

impl WinDisplayManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn remember(&mut self, snapshot: ArrangementSnapshot) {
        self.undo_stack.push(snapshot);
        if self.undo_stack.len() > 20 {
            self.undo_stack.remove(0);
        }
    }

    /// Enumerate all active physical displays via `QueryDisplayConfig`.
    pub fn fetch_physical_displays(&self) -> Result<Vec<DisplayInfo>, DisplayError> {
        let (paths, modes) = query_active_config()?;

        // Count active targets per VidPN source to detect cloned/mirrored displays.
        let mut source_counts: HashMap<DisplayId, usize> = HashMap::new();
        for path in &paths {
            let id = source_id_from_path(path);
            *source_counts.entry(id).or_insert(0) += 1;
        }

        let mut seen = BTreeSet::new();
        let mut displays = Vec::new();

        for path in &paths {
            let id = source_id_from_path(path);
            if !seen.insert(id) {
                continue;
            }

            let source_idx = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
            let Some(mode) = modes.get(source_idx) else {
                continue;
            };
            if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                continue;
            }

            let source_mode = unsafe { mode.Anonymous.sourceMode };
            let x = source_mode.position.x as f64;
            let y = source_mode.position.y as f64;
            let width = source_mode.width as f64;
            let height = source_mode.height as f64;
            let is_main = source_mode.position.x == 0 && source_mode.position.y == 0;
            let is_mirrored = source_counts.get(&id).copied().unwrap_or(0) > 1;

            let tech = path.targetInfo.outputTechnology;
            let is_built_in = tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED;

            let gdi_name = get_source_gdi_name(path).unwrap_or_default();
            let (friendly, hw_key) = get_target_identity(path);
            let name = if !friendly.is_empty() {
                friendly
            } else if is_built_in {
                "Built-in Display".to_string()
            } else if !gdi_name.is_empty() {
                gdi_name.trim_start_matches(r"\\.\").to_string()
            } else {
                format!("Display {}", id.source_id + 1)
            };

            let dpi_scale = get_dpi_scale_for_rect(
                source_mode.position.x,
                source_mode.position.y,
                source_mode.width as i32,
                source_mode.height as i32,
            );

            displays.push(DisplayInfo {
                id,
                hardware_key: hw_key,
                name,
                gdi_name,
                is_built_in,
                is_main,
                is_mirrored,
                bounds: Rect::new(x, y, width, height),
                dpi_scale,
                is_simulated: false,
            });
        }

        // Stable ordering: built-in first, then primary, then left-to-right.
        displays.sort_by(|a, b| {
            b.is_built_in
                .cmp(&a.is_built_in)
                .then_with(|| b.is_main.cmp(&a.is_main))
                .then_with(|| a.bounds.x.total_cmp(&b.bounds.x))
                .then_with(|| a.bounds.y.total_cmp(&b.bounds.y))
                .then_with(|| a.id.cmp(&b.id))
        });

        Ok(displays)
    }

    /// Apply a new desktop pixel origin to a single display via `SetDisplayConfig`.
    pub fn apply_origin(
        &mut self,
        target_id: DisplayId,
        new_origin: IntPoint,
        all_displays: &[DisplayInfo],
        save_undo_label: Option<&str>,
    ) -> Result<Vec<DisplayInfo>, DisplayError> {
        let mut updates = BTreeMap::new();
        updates.insert(target_id, new_origin);
        self.apply_origins(&updates, all_displays, save_undo_label)
    }

    /// Apply a map of origins atomically via `SetDisplayConfig`.
    pub fn apply_origins(
        &mut self,
        updates: &BTreeMap<DisplayId, IntPoint>,
        all_displays: &[DisplayInfo],
        save_undo_label: Option<&str>,
    ) -> Result<Vec<DisplayInfo>, DisplayError> {
        let (paths, mut modes) = query_active_config()?;

        // Map DisplayId -> source mode index
        let mut source_mode_indices: HashMap<DisplayId, usize> = HashMap::new();
        for path in &paths {
            let id = source_id_from_path(path);
            let idx = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
            if let Some(mode) = modes.get(idx)
                && mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
            {
                source_mode_indices.insert(id, idx);
            }
        }

        for (&id, &origin) in updates {
            let Some(&idx) = source_mode_indices.get(&id) else {
                return Err(DisplayError::DisplayNotFound(id));
            };
            modes[idx].Anonymous.sourceMode.position = POINTL {
                x: origin.x,
                y: origin.y,
            };
        }

        // Verify at least one active source remains at (0, 0).
        let has_primary_at_zero = source_mode_indices.values().any(|&idx| unsafe {
            let pos = modes[idx].Anonymous.sourceMode.position;
            pos.x == 0 && pos.y == 0
        });
        if !has_primary_at_zero {
            return Err(DisplayError::InvalidPrimaryOrigin);
        }

        let status = unsafe {
            SetDisplayConfig(
                Some(&paths),
                Some(&modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE,
            )
        };
        if status != ERROR_SUCCESS.0 as i32 {
            return Err(DisplayError::ApplyFailed(status as u32));
        }

        if let Some(label) = save_undo_label {
            self.remember(ArrangementSnapshot::capture(all_displays, label));
        }

        self.fetch_physical_displays()
    }

    /// Apply an entire snapshot (e.g. Undo).
    pub fn apply_snapshot(
        &mut self,
        snapshot: &ArrangementSnapshot,
    ) -> Result<Vec<DisplayInfo>, DisplayError> {
        let current = self.fetch_physical_displays()?;
        let current_ids: BTreeSet<DisplayId> = current.iter().map(|d| d.id).collect();
        let snap_ids: BTreeSet<DisplayId> = snapshot.origins.keys().copied().collect();
        if current_ids != snap_ids {
            return Err(DisplayError::ChangedConfiguration);
        }
        let main_ok = current
            .iter()
            .all(|d| !d.is_main || snapshot.origins.get(&d.id) == Some(&IntPoint::ZERO));
        if !main_ok {
            return Err(DisplayError::ChangedConfiguration);
        }

        let restored = self.apply_origins(&snapshot.origins, &current, None)?;
        let matches = restored.len() == current.len()
            && restored
                .iter()
                .all(|d| snapshot.origins.get(&d.id) == Some(&d.bounds.int_origin()));
        if !matches {
            return Err(DisplayError::ChangedConfiguration);
        }
        Ok(restored)
    }

    pub fn undo_last_change(&mut self) -> Result<Option<Vec<DisplayInfo>>, DisplayError> {
        let Some(last) = self.undo_stack.last().cloned() else {
            return Ok(None);
        };
        let restored = self.apply_snapshot(&last)?;
        self.undo_stack.pop();
        Ok(Some(restored))
    }
}

fn query_active_config(
) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>), DisplayError> {
    loop {
        let mut path_count: u32 = 0;
        let mut mode_count: u32 = 0;
        let err = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        if err != ERROR_SUCCESS {
            return Err(DisplayError::QueryFailed(err.0));
        }

        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let err = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        if err == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if err != ERROR_SUCCESS {
            return Err(DisplayError::QueryFailed(err.0));
        }
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        return Ok((paths, modes));
    }
}

fn source_id_from_path(path: &DISPLAYCONFIG_PATH_INFO) -> DisplayId {
    DisplayId::new(
        path.sourceInfo.adapterId.LowPart,
        path.sourceInfo.adapterId.HighPart,
        path.sourceInfo.id,
    )
}

fn get_source_gdi_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut info = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
    if status != ERROR_SUCCESS.0 as i32 {
        return None;
    }
    Some(utf16_nul_to_string(&info.viewGdiDeviceName))
}

fn get_target_identity(path: &DISPLAYCONFIG_PATH_INFO) -> (String, String) {
    let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
    let rotation = path.targetInfo.rotation.0;
    if status != ERROR_SUCCESS.0 as i32 {
        let fallback = format!(
            "target-{}-{}-r{rotation}",
            path.targetInfo.adapterId.LowPart, path.targetInfo.id
        );
        return (String::new(), fallback);
    }

    let friendly = utf16_nul_to_string(&info.monitorFriendlyDeviceName);
    let device_path = utf16_nul_to_string(&info.monitorDevicePath);
    let path_hash = fnv1a_64(device_path.as_bytes());
    let hw_key = format!(
        "{:04x}-{:04x}-{:016x}-r{rotation}",
        info.edidManufactureId, info.edidProductCodeId, path_hash
    );
    (friendly, hw_key)
}

fn get_dpi_scale_for_rect(x: i32, y: i32, width: i32, height: i32) -> f64 {
    let center = POINT {
        x: x + width / 2,
        y: y + height / 2,
    };
    let hmon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }.is_ok()
        && dpi_x > 0
    {
        return dpi_x as f64 / 96.0;
    }
    1.0
}

fn utf16_nul_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Detect whether Windows is currently configured in Dark Mode for apps.
pub fn is_system_dark_mode() -> bool {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if err == ERROR_SUCCESS {
        value == 0
    } else {
        true
    }
}
