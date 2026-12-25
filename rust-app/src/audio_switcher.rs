//! Windows 零外部依賴預設播放音訊裝置切換模組（Phase 15，1:1 移植自 Python `audio_switcher.py`）。
//!
//! 職責單一：
//! - 讀取 Windows 啟用中的音訊播放裝置清單（含自動辨識 ESP32 Fishing Speaker）。
//! - 透過 Core Audio COM（`IMMDeviceEnumerator` / `IPolicyConfig`）即時查詢與切換預設播放裝置。
//! - 只在使用者按切換／還原（主控台、手機或 S31），或開了「釣魚時自動切換」而開始、停止釣魚時才動作。

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub label: String,
}

/// S31 七吋板的 USB 喇叭
fn is_s31_speaker_label(label: &str) -> bool {
    label.to_ascii_lowercase().contains("s31 speaker")
}

/// 判斷裝置名稱是否屬於板子的釣魚喇叭（主按鍵器或 S31）
pub fn is_esp32_speaker_label(label: &str) -> bool {
    let low = label.to_ascii_lowercase();
    low.contains("esp32") || low.contains("fishing speaker") || is_s31_speaker_label(label)
}

/// 列出目前 Windows 所有啟用中的音訊播放裝置
pub fn list_active_playback_devices() -> Vec<AudioDevice> {
    platform::list_active_playback_devices()
}

/// 查詢目前 Windows 預設播放裝置的 Endpoint ID
pub fn get_default_playback_id() -> Option<String> {
    platform::get_default_playback_id()
}

/// 切換 Windows 預設播放裝置（Console / Multimedia / Communications 三角色同步切換）
pub fn set_default_playback_id(device_id: &str) -> Result<(), String> {
    if device_id.trim().is_empty() {
        return Err("音訊裝置 ID 不可為空".to_owned());
    }
    platform::set_default_playback_id(device_id)
}

/// 魔獸在 Windows「音量混音程式」若被綁到固定喇叭，就不會跟著預設裝置切換。
/// 有綁定就解除（改回「預設」）並回傳 true；沒綁定或魔獸沒開回傳 false。
pub fn unbind_wow_output() -> Result<bool, String> {
    match platform::wow_pid() {
        Some(pid) => platform::unbind_app_output(pid),
        None => Ok(false),
    }
}

/// 尋找選用的那塊板子的喇叭；兩塊都接著時不能拿錯，聲音要送到負責釣魚的那塊
pub fn find_esp32_speaker(devices: &[AudioDevice], s31: bool) -> Option<&AudioDevice> {
    devices.iter().find(|d| is_esp32_speaker_label(&d.label) && is_s31_speaker_label(&d.label) == s31)
}

/// 「還原原本喇叭」的對象：有記住的原本裝置就用它；
/// 沒有（例如主控台重開後記憶消失）而目前預設是 ESP32 釣魚喇叭時，改用第一個非 ESP32 的播放裝置
pub fn restore_target(devices: &[AudioDevice], remembered: Option<&str>, current: Option<&str>) -> Option<String> {
    if let Some(id) = remembered {
        return Some(id.to_owned());
    }
    let cur = current?;
    let cur_is_esp = devices.iter().any(|d| d.id.eq_ignore_ascii_case(cur) && is_esp32_speaker_label(&d.label));
    if !cur_is_esp {
        return None;
    }
    devices.iter().find(|d| !is_esp32_speaker_label(&d.label)).map(|d| d.id.clone())
}

/// 依裝置 ID 查詢友善名稱
pub fn label_for_id<'a>(devices: &'a [AudioDevice], id: &str) -> &'a str {
    devices
        .iter()
        .find(|d| d.id.eq_ignore_ascii_case(id))
        .map(|d| d.label.as_str())
        .unwrap_or("未知裝置")
}

#[cfg(windows)]
mod platform {
    use super::AudioDevice;
    use std::ffi::c_void;
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_VALUE_TYPE,
    };

    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;
    const E_MULTIMEDIA: u32 = 1;
    const E_COMMUNICATIONS: u32 = 2;

    const CLSID_MM_DEVICE_ENUMERATOR: GUID =
        GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
    const IID_IMM_DEVICE_ENUMERATOR: GUID =
        GUID::from_u128(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
    const CLSID_POLICY_CONFIG_CLIENT: GUID =
        GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
    const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xF8679F50_850A_41CF_9C72_430F290290C8);
    const IID_IPOLICY_CONFIG_VISTA: GUID =
        GUID::from_u128(0x568B9108_44BF_40B4_9006_86AFE5B5A620);

    fn encode_wide(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    unsafe fn reg_query_dword(hkey: HKEY, name: &str) -> Option<u32> {
        let wname = encode_wide(name);
        let mut val: u32 = 0;
        let mut sz = std::mem::size_of::<u32>() as u32;
        let mut ty = REG_VALUE_TYPE::default();
        let err = RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut sz),
        );
        if err.is_ok() {
            Some(val)
        } else {
            None
        }
    }

    unsafe fn reg_query_string(hkey: HKEY, name: &str) -> Option<String> {
        let wname = encode_wide(name);
        let mut buf = [0u16; 256];
        let mut sz = (buf.len() * 2) as u32;
        let mut ty = REG_VALUE_TYPE::default();
        let err = RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut sz),
        );
        if err.is_err() || sz < 2 {
            return None;
        }
        let len_u16 = (sz as usize / 2).min(buf.len());
        let trimmed = buf[..len_u16]
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .collect::<Vec<u16>>();
        Some(String::from_utf16_lossy(&trimmed))
    }

    pub fn list_active_playback_devices() -> Vec<AudioDevice> {
        let mut out = Vec::new();
        let root_path = encode_wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render");
        unsafe {
            let mut root_key = HKEY::default();
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(root_path.as_ptr()),
                0,
                KEY_READ,
                &mut root_key,
            )
            .is_err()
            {
                return out;
            }

            let mut idx = 0u32;
            loop {
                let mut name_buf = [0u16; 128];
                let mut name_len = name_buf.len() as u32;
                let res = RegEnumKeyExW(
                    root_key,
                    idx,
                    windows::core::PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    windows::core::PWSTR::null(),
                    None,
                    None,
                );
                if res.is_err() {
                    break;
                }
                idx += 1;
                let guid = String::from_utf16_lossy(&name_buf[..name_len as usize]);

                let mut dev_key = HKEY::default();
                let guid_w = encode_wide(&guid);
                if RegOpenKeyExW(root_key, PCWSTR(guid_w.as_ptr()), 0, KEY_READ, &mut dev_key)
                    .is_ok()
                {
                    let state = reg_query_dword(dev_key, "DeviceState").unwrap_or(0);
                    let _ = RegCloseKey(dev_key);
                    if state != 1 {
                        // 僅列出 DEVICE_STATE_ACTIVE
                        continue;
                    }
                } else {
                    continue;
                }

                let prop_path = encode_wide(&format!(r"{}\Properties", guid));
                let mut prop_key = HKEY::default();
                if RegOpenKeyExW(
                    root_key,
                    PCWSTR(prop_path.as_ptr()),
                    0,
                    KEY_READ,
                    &mut prop_key,
                )
                .is_ok()
                {
                    let friendly =
                        reg_query_string(prop_key, "{a45c254e-df1c-4efd-8020-67d146a850e0},2")
                            .unwrap_or_default();
                    let desc =
                        reg_query_string(prop_key, "{b3f8fa53-0004-438e-9003-51a46e139bfc},6")
                            .unwrap_or_default();
                    let _ = RegCloseKey(prop_key);
                    if !friendly.is_empty() || !desc.is_empty() {
                        let label = if desc.is_empty() {
                            friendly
                        } else if friendly.is_empty() {
                            desc
                        } else {
                            format!("{} ({})", friendly, desc)
                        };
                        out.push(AudioDevice {
                            id: format!("{{0.0.0.00000000}}.{}", guid),
                            label,
                        });
                    }
                }
            }
            let _ = RegCloseKey(root_key);
        }
        out
    }

    unsafe fn com_release(obj: *mut c_void) {
        if !obj.is_null() {
            let vtable = *(obj as *const *const *const c_void);
            let release: extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*vtable.add(2));
            release(obj);
        }
    }

    unsafe fn co_create_raw(clsid: &GUID, iid: &GUID) -> Option<*mut c_void> {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // 透過 Raw COM 介面指標建立（與 Python ctypes.windll.ole32.CoCreateInstance 相同）
        let raw_ptr: Result<windows::core::IUnknown, _> = CoCreateInstance(clsid, None, CLSCTX_ALL);
        let unk = raw_ptr.ok()?;
        let unk_raw = windows::core::Interface::as_raw(&unk);
        let vtable = *(unk_raw as *const *const *const c_void);
        let qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtable.add(0));
        let mut out: *mut c_void = std::ptr::null_mut();
        let hr = qi(unk_raw, iid as *const GUID, &mut out);
        if hr == 0 && !out.is_null() {
            Some(out)
        } else {
            None
        }
    }

    pub fn get_default_playback_id() -> Option<String> {
        unsafe {
            let enum_ptr = co_create_raw(&CLSID_MM_DEVICE_ENUMERATOR, &IID_IMM_DEVICE_ENUMERATOR)?;
            let vtable = *(enum_ptr as *const *const *const c_void);
            let get_def: extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32 =
                std::mem::transmute(*vtable.add(4));
            let mut dev_ptr: *mut c_void = std::ptr::null_mut();
            let hr = get_def(enum_ptr, E_RENDER, E_MULTIMEDIA, &mut dev_ptr);
            if hr != 0 || dev_ptr.is_null() {
                com_release(enum_ptr);
                return None;
            }

            let dev_vtable = *(dev_ptr as *const *const *const c_void);
            let get_id: extern "system" fn(*mut c_void, *mut *mut u16) -> i32 =
                std::mem::transmute(*dev_vtable.add(5));
            let mut pwstr: *mut u16 = std::ptr::null_mut();
            let hr2 = get_id(dev_ptr, &mut pwstr);
            let result = if hr2 == 0 && !pwstr.is_null() {
                let mut len = 0usize;
                while *pwstr.add(len) != 0 && len < 512 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(pwstr, len));
                CoTaskMemFree(Some(pwstr as *const c_void));
                Some(s)
            } else {
                None
            };

            com_release(dev_ptr);
            com_release(enum_ptr);
            result
        }
    }

    pub fn set_default_playback_id(device_id: &str) -> Result<(), String> {
        let wide = encode_wide(device_id);
        unsafe {
            let policy_ptr = co_create_raw(&CLSID_POLICY_CONFIG_CLIENT, &IID_IPOLICY_CONFIG)
                .or_else(|| co_create_raw(&CLSID_POLICY_CONFIG_CLIENT, &IID_IPOLICY_CONFIG_VISTA))
                .ok_or_else(|| "無法建立 Windows IPolicyConfig COM 介面".to_owned())?;

            let vtable = *(policy_ptr as *const *const *const c_void);
            let set_ep: extern "system" fn(*mut c_void, *const u16, u32) -> i32 =
                std::mem::transmute(*vtable.add(13));
            let mut all_ok = true;
            for role in [E_CONSOLE, E_MULTIMEDIA, E_COMMUNICATIONS] {
                if set_ep(policy_ptr, wide.as_ptr(), role) != 0 {
                    all_ok = false;
                }
            }
            com_release(policy_ptr);
            if all_ok {
                Ok(())
            } else {
                Err("切換預設音訊裝置時有部分角色設定失敗".to_owned())
            }
        }
    }

    pub fn wow_pid() -> Option<u32> {
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let hwnd = crate::wgc::wow_hwnd()?;
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        (pid != 0).then_some(pid)
    }

    /// 各 Windows 版本的 IAudioPolicyConfigFactory（「音量混音程式」用的同一個介面；新版在前）
    const IID_AUDIO_POLICY_FACTORY: [GUID; 2] = [
        GUID::from_u128(0xAB3D4648_E242_459F_B02F_541C70306324),
        GUID::from_u128(0x2A59116D_6C4F_45E0_A74F_707E3FEF9258),
    ];
    const SLOT_SET_APP_ENDPOINT: usize = 25;
    const SLOT_GET_APP_ENDPOINT: usize = 26;

    /// 取得音量混音程式的介面，用完自動釋放
    struct AppPolicy(*mut c_void);

    impl AppPolicy {
        fn open() -> Result<Self, String> {
            use windows::core::{IUnknown, Interface, HSTRING};
            use windows::Win32::System::WinRT::RoGetActivationFactory;
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let unk: IUnknown = RoGetActivationFactory(&HSTRING::from("Windows.Media.Internal.AudioPolicyConfig"))
                    .map_err(|e| format!("無法開啟音量混音設定：{e}"))?;
                for iid in &IID_AUDIO_POLICY_FACTORY {
                    let mut out: *mut c_void = std::ptr::null_mut();
                    if unk.query(iid, &mut out).is_ok() && !out.is_null() {
                        return Ok(Self(out));
                    }
                }
            }
            Err("這版 Windows 不支援由程式改魔獸的輸出裝置".to_owned())
        }

        unsafe fn slot(&self, i: usize) -> *const c_void {
            *(*(self.0 as *const *const *const c_void)).add(i)
        }

        /// 這個程式綁定的輸出裝置；沒綁定回傳空字串
        fn get(&self, pid: u32, role: u32) -> Result<String, String> {
            use windows::core::HSTRING;
            let mut id = HSTRING::new();
            let hr = unsafe {
                let f: extern "system" fn(*mut c_void, u32, u32, u32, *mut HSTRING) -> i32 =
                    std::mem::transmute(self.slot(SLOT_GET_APP_ENDPOINT));
                f(self.0, pid, E_RENDER, role, &mut id)
            };
            if hr < 0 {
                return Err(format!("讀不到魔獸的輸出裝置（0x{:08X}）", hr as u32));
            }
            Ok(id.to_string_lossy())
        }

        /// 改回「預設」
        fn clear(&self, pid: u32, role: u32) -> Result<(), String> {
            let hr = unsafe {
                let f: extern "system" fn(*mut c_void, u32, u32, u32, *mut c_void) -> i32 =
                    std::mem::transmute(self.slot(SLOT_SET_APP_ENDPOINT));
                f(self.0, pid, E_RENDER, role, std::ptr::null_mut())
            };
            if hr < 0 {
                return Err(format!("改不了魔獸的輸出裝置（0x{:08X}）", hr as u32));
            }
            Ok(())
        }
    }

    impl Drop for AppPolicy {
        fn drop(&mut self) {
            unsafe { com_release(self.0) };
        }
    }

    #[cfg(test)]
    pub fn app_output_bindings(pid: u32) -> Result<Vec<String>, String> {
        let p = AppPolicy::open()?;
        [E_CONSOLE, E_MULTIMEDIA].iter().map(|r| p.get(pid, *r)).collect()
    }

    pub fn unbind_app_output(pid: u32) -> Result<bool, String> {
        let p = AppPolicy::open()?;
        let mut changed = false;
        for role in [E_CONSOLE, E_MULTIMEDIA] {
            if !p.get(pid, role)?.is_empty() {
                p.clear(pid, role)?;
                changed = true;
            }
        }
        Ok(changed)
    }
}

#[cfg(not(windows))]
mod platform {
    use super::AudioDevice;
    pub fn list_active_playback_devices() -> Vec<AudioDevice> {
        Vec::new()
    }
    pub fn get_default_playback_id() -> Option<String> {
        None
    }
    pub fn set_default_playback_id(_device_id: &str) -> Result<(), String> {
        Err("音訊切換目前僅支援 Windows 平台".to_owned())
    }
    pub fn wow_pid() -> Option<u32> {
        None
    }
    pub fn unbind_app_output(_pid: u32) -> Result<bool, String> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn restore_target_falls_back_to_non_esp_device() {
        let devs = vec![
            AudioDevice { id: "A".into(), label: "喇叭 (Realtek(R) Audio)".into() },
            AudioDevice { id: "E".into(), label: "喇叭 (ESP32 Fishing Speaker)".into() },
        ];
        assert_eq!(restore_target(&devs, Some("X"), Some("E")).as_deref(), Some("X"));
        assert_eq!(restore_target(&devs, None, Some("E")).as_deref(), Some("A"));
        assert_eq!(restore_target(&devs, None, Some("A")), None);
        assert_eq!(restore_target(&devs, None, None), None);
    }

    use super::*;

    /// 只讀：印出魔獸目前綁定的輸出裝置
    #[cfg(windows)]
    #[test]
    #[ignore = "讀真實的 Windows 音訊設定"]
    fn app_binding_probe() {
        let pid = platform::wow_pid().expect("魔獸沒開");
        println!("self={:?}", platform::app_output_bindings(std::process::id()));
        println!("wow={:?}", platform::app_output_bindings(pid).unwrap());
    }

    /// 會真的解除魔獸的喇叭綁定
    #[cfg(windows)]
    #[test]
    #[ignore = "會改 Windows 音訊設定，需開著魔獸"]
    fn unbind_wow_live() {
        println!("changed={:?}", unbind_wow_output());
        let pid = platform::wow_pid().expect("魔獸沒開");
        assert!(platform::app_output_bindings(pid).unwrap().iter().all(|s| s.is_empty()));
    }

    /// 先切到電腦喇叭、再切到 ESP32 停 8 秒後還原，期間用 fish_status 看有沒有收到聲音
    #[cfg(windows)]
    #[test]
    #[ignore = "會暫時切換 Windows 預設喇叭"]
    fn switch_to_esp32_and_back_live() {
        let prev = get_default_playback_id().expect("沒有預設喇叭");
        let devs = list_active_playback_devices();
        let esp = find_esp32_speaker(&devs, false).expect("沒有 ESP32 喇叭").id.clone();
        println!("before={}", label_for_id(&devs, &prev));
        // 一定要真的「換」過裝置，執行中的程式才會收到通知
        let other = devs.iter().find(|d| !is_esp32_speaker_label(&d.label)).expect("沒有電腦喇叭").id.clone();
        set_default_playback_id(&other).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        set_default_playback_id(&esp).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(8));
        set_default_playback_id(&prev).unwrap();
        println!("after={}", label_for_id(&devs, &get_default_playback_id().unwrap()));
    }

    #[test]
    fn finds_esp32_fishing_speaker_case_insensitively() {
        let list = vec![
            AudioDevice {
                id: "dev1".to_owned(),
                label: "Speakers (Realtek High Definition Audio)".to_owned(),
            },
            AudioDevice {
                id: "dev2".to_owned(),
                label: "喇叭 (ESP32 Fishing Speaker)".to_owned(),
            },
            AudioDevice {
                id: "dev3".to_owned(),
                label: "喇叭 (S31 Speaker)".to_owned(),
            },
        ];
        assert_eq!(find_esp32_speaker(&list, true).map(|d| d.id.as_str()), Some("dev3"));
        assert_eq!(find_esp32_speaker(&list[..2], true), None);
        assert_eq!(restore_target(&list, None, Some("dev3")).as_deref(), Some("dev1"));
        let found = find_esp32_speaker(&list, false).expect("應能辨識 ESP32 釣魚喇叭");
        assert_eq!(found.id, "dev2");
        assert_eq!(label_for_id(&list, "DEV1"), list[0].label);
    }
}
