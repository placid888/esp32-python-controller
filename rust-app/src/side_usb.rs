//! S31 副屏的 USB 通道（板子 High-Speed 孔的 WinUSB 介面，免裝驅動）。內容格式與 TCP 8893 相同

use std::io::{Error, ErrorKind, Result};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Devices::Usb::{
    WinUsb_AbortPipe, WinUsb_ControlTransfer, WinUsb_Free, WinUsb_Initialize, WinUsb_ReadPipe, WinUsb_SetPipePolicy, WinUsb_WritePipe,
    PIPE_TRANSFER_TIMEOUT, SHORT_PACKET_TERMINATE, WINUSB_INTERFACE_HANDLE, WINUSB_PIPE_POLICY, WINUSB_SETUP_PACKET,
};
use windows::Win32::Foundation::{CloseHandle, ERROR_SEM_TIMEOUT, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

/// 與韌體 usb_link.c 相同
const GUID_SCREEN: GUID = GUID::from_u128(0x6B3A5F0E_2C41_4D8A_9E57_53333153435E);
const EP_OUT: u8 = 0x02;
const EP_IN: u8 = 0x82;
const REQ_OPEN: u8 = 2;
/// 一次讀取的大小；要是封包大小的倍數
pub const READ_SIZE: usize = 512;

pub struct UsbPipe {
    file: HANDLE,
    usb: WINUSB_INTERFACE_HANDLE,
}

// WinUSB 允許不同執行緒同時用不同的端點
unsafe impl Send for UsbPipe {}
unsafe impl Sync for UsbPipe {}

fn io(e: windows::core::Error) -> Error {
    if e.code() == ERROR_SEM_TIMEOUT.to_hresult() {
        Error::new(ErrorKind::TimedOut, "USB 逾時")
    } else {
        Error::other(e.message())
    }
}

/// 接上的 S31 副屏介面路徑（以 0 結尾）
fn path() -> Option<Vec<u16>> {
    unsafe {
        let mut n = 0u32;
        if CM_Get_Device_Interface_List_SizeW(&mut n, &GUID_SCREEN, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS || n < 2 {
            return None;
        }
        let mut b = vec![0u16; n as usize];
        if CM_Get_Device_Interface_ListW(&GUID_SCREEN, PCWSTR::null(), &mut b, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return None;
        }
        let end = b.iter().position(|c| *c == 0)?;
        b.truncate(end + 1);
        (end > 0).then_some(b)
    }
}

pub fn present() -> bool {
    path().is_some()
}

impl UsbPipe {
    /// 開通道並等板子回覆號碼；回傳板子接著送來、還沒處理的資料
    pub fn open() -> Result<(Self, Vec<u8>)> {
        static NONCE: AtomicU16 = AtomicU16::new(0);
        let p = path().ok_or_else(|| Error::new(ErrorKind::NotFound, "沒有接上 S31 的 USB"))?;
        let s = unsafe {
            let access = 0xC000_0000; // GENERIC_READ | GENERIC_WRITE
            let file = CreateFileW(PCWSTR(p.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).map_err(io)?;
            let mut usb = WINUSB_INTERFACE_HANDLE::default();
            if let Err(e) = WinUsb_Initialize(file, &mut usb) {
                let _ = CloseHandle(file);
                return Err(io(e));
            }
            Self { file, usb }
        };
        s.policy(EP_IN, PIPE_TRANSFER_TIMEOUT, &40u32.to_ne_bytes())?;
        s.policy(EP_OUT, PIPE_TRANSFER_TIMEOUT, &4000u32.to_ne_bytes())?;
        // 每筆都以短封包結尾，板子才知道這一筆送完了
        s.policy(EP_OUT, SHORT_PACKET_TERMINATE, &[1])?;
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed).wrapping_add(std::process::id() as u16);
        s.control(nonce, 1)?;
        // 可能還留著上一次連線的回覆，找到這次的號碼為止
        let mut want = *b"S31O\0\0\0\0";
        want[4..6].copy_from_slice(&nonce.to_le_bytes());
        let (t, mut got, mut b) = (Instant::now(), Vec::new(), [0u8; READ_SIZE]);
        while t.elapsed() < Duration::from_millis(2500) {
            match s.read(&mut b) {
                Ok(n) => got.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == ErrorKind::TimedOut => {}
                Err(e) => return Err(e),
            }
            // 號碼後面一定接著一筆狀態（S31I），等它一起到
            if let Some(i) = got.windows(8).position(|w| w == want).filter(|i| got.len() >= i + 16) {
                return Ok((s, got.split_off(i + 8)));
            }
        }
        Err(Error::new(ErrorKind::TimedOut, "S31 的 USB 沒有回應"))
    }

    fn policy(&self, ep: u8, kind: WINUSB_PIPE_POLICY, v: &[u8]) -> Result<()> {
        unsafe { WinUsb_SetPipePolicy(self.usb, ep, kind, v.len() as u32, v.as_ptr().cast()) }.map_err(io)
    }

    fn control(&self, value: u16, index: u16) -> Result<()> {
        let p = WINUSB_SETUP_PACKET { RequestType: 0x40, Request: REQ_OPEN, Value: value, Index: index, Length: 0 };
        unsafe { WinUsb_ControlTransfer(self.usb, p, None, None, None) }.map_err(io)
    }

    /// 最多等 40 ms，沒資料回 TimedOut
    pub fn read(&self, b: &mut [u8; READ_SIZE]) -> Result<usize> {
        let mut n = 0u32;
        unsafe { WinUsb_ReadPipe(self.usb, EP_IN, Some(b), Some(&mut n), None) }.map_err(io)?;
        Ok(n as usize)
    }

    /// 取消正在等的寫入
    pub fn abort_write(&self) {
        let _ = unsafe { WinUsb_AbortPipe(self.usb, EP_OUT) };
    }

    pub fn write_all(&self, b: &[u8]) -> Result<()> {
        let mut n = 0u32;
        unsafe { WinUsb_WritePipe(self.usb, EP_OUT, b, Some(&mut n), None) }.map_err(io)?;
        if n as usize == b.len() { Ok(()) } else { Err(ErrorKind::WriteZero.into()) }
    }
}

impl Drop for UsbPipe {
    fn drop(&mut self) {
        let _ = self.control(0, 0);
        unsafe {
            let _ = WinUsb_Free(self.usb);
            let _ = CloseHandle(self.file);
        }
    }
}
