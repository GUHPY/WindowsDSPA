use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey,
    RegCreateKeyW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::{PCWSTR, w};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("WindowsDSPA");
const LEGACY_VALUE_NAME: PCWSTR = w!("Dispa");

pub fn is_autostart_enabled() -> bool {
    let mut size: u32 = 0;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    err == ERROR_SUCCESS && size > 2
}

pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let cmd = format!("\"{}\" --minimized", exe.display());
        let mut wide: Vec<u16> = cmd.encode_utf16().collect();
        wide.push(0);

        let mut hkey = HKEY::default();
        let err = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, RUN_KEY, &mut hkey) };
        if err != ERROR_SUCCESS {
            return Err(format!("Could not open Run registry key (error {}).", err.0));
        }

        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2)
        };
        let set_err = unsafe { RegSetValueExW(hkey, VALUE_NAME, None, REG_SZ, Some(bytes)) };
        let _ = unsafe { RegDeleteValueW(hkey, LEGACY_VALUE_NAME) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if set_err != ERROR_SUCCESS {
            return Err(format!("Could not write Run registry value (error {}).", set_err.0));
        }
        Ok(())
    } else {
        let mut hkey = HKEY::default();
        let err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                None,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if err != ERROR_SUCCESS {
            return Ok(());
        }
        let _ = unsafe { RegDeleteValueW(hkey, VALUE_NAME) };
        let _ = unsafe { RegDeleteValueW(hkey, LEGACY_VALUE_NAME) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        Ok(())
    }
}
