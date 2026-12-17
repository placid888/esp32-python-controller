//! Windows.Graphics.Capture：直接在顯示卡裡拿到魔獸視窗的畫面（不經 CPU）。
//! GDI 截圖每張要把整個桌面從顯示卡讀回記憶體再縮小（約 50 ms），這裡只拿到一張 GPU 貼圖，
//! 交給 hw_video 的影片處理器縮圖、轉 NV12、Quick Sync 編碼。

use windows::core::Interface;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

pub struct WindowCapture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    device: IDirect3DDevice,
    size: (i32, i32),
}

fn e(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |x| format!("{what}：{x}")
}

impl WindowCapture {
    pub fn new(d3d: &ID3D11Device, hwnd: HWND) -> Result<Self, String> {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
            if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
                return Err("這台電腦不支援視窗擷取".to_owned());
            }
            let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .map_err(e("視窗擷取初始化"))?;
            let item: GraphicsCaptureItem = interop.CreateForWindow(hwnd).map_err(e("無法擷取魔獸視窗"))?;
            let dxgi: IDXGIDevice = d3d.cast().map_err(e("IDXGIDevice"))?;
            let device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
                .and_then(|i| i.cast())
                .map_err(e("WinRT 裝置"))?;
            let sz = item.Size().map_err(e("視窗大小"))?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                sz,
            )
            .map_err(e("建立擷取緩衝"))?;
            let session = pool.CreateCaptureSession(&item).map_err(e("建立擷取工作"))?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            // 不畫黃色外框（Windows 11）
            let _ = session.SetIsBorderRequired(false);
            session.StartCapture().map_err(e("開始擷取"))?;
            Ok(Self { pool, session, device, size: (sz.Width, sz.Height) })
        }
    }

    /// 拿最新一格（把排隊的舊格丟掉）；沒有新畫面回傳 None。回傳貼圖與內容大小
    pub fn latest(&mut self) -> Result<Option<(ID3D11Texture2D, i32, i32)>, String> {
        let mut last = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            last = Some(f);
        }
        let Some(f) = last else { return Ok(None) };
        let cs = f.ContentSize().map_err(e("畫面大小"))?;
        if (cs.Width, cs.Height) != self.size && cs.Width > 0 && cs.Height > 0 {
            // 視窗大小變了：重建緩衝，這一格照用
            self.size = (cs.Width, cs.Height);
            let _ = self.pool.Recreate(&self.device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, cs);
        }
        let surf = f.Surface().map_err(e("畫面"))?;
        let access: IDirect3DDxgiInterfaceAccess = surf.cast().map_err(e("畫面介面"))?;
        let tex: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(e("畫面貼圖"))?;
        Ok(Some((tex, cs.Width.min(self.size.0), cs.Height.min(self.size.1))))
    }
}

impl Drop for WindowCapture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// 找魔獸視窗
pub fn wow_hwnd() -> Option<HWND> {
    ["魔獸世界\0", "World of Warcraft\0", "魔兽世界\0"].iter().find_map(|t| {
        let w: Vec<u16> = t.encode_utf16().collect();
        unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(None, windows::core::PCWSTR(w.as_ptr())) }
            .ok()
            .filter(|h| !h.0.is_null())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 手動：魔獸開著時跑，看 3 秒能拿到幾格（上蓋闔上也要能拿到）
    #[test]
    #[ignore]
    fn wgc_probe() {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
        use windows::Win32::Graphics::Direct3D11::*;
        let mut dev = None;
        unsafe {
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, None, D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None)
                .unwrap();
        }
        let dev = dev.unwrap();
        let hwnd = wow_hwnd().expect("魔獸沒開");
        let mut cap = WindowCapture::new(&dev, hwnd).unwrap();
        let start = std::time::Instant::now();
        let (mut n, mut size) = (0, (0, 0));
        while start.elapsed().as_secs() < 3 {
            if let Some((_, w, h)) = cap.latest().unwrap() {
                n += 1;
                size = (w, h);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        println!("WGC 3 秒 → {n} 格（每秒 {:.1}），大小 {:?}", n as f64 / 3.0, size);
    }
}

#[cfg(test)]
mod perf {
    /// 手動：視窗擷取＋內顯編碼，每格各步驟花多少時間
    /// 各種輸出寬度的編碼耗時、實際格數與流量
    #[test]
    #[ignore = "需開著魔獸"]
    fn wgc_encode_sizes() {
        use crate::hw_video::HwEncoder;
        let hwnd = super::wow_hwnd().expect("魔獸沒開");
        let src = crate::vision::Rect { left: 0, top: 0, width: 1920, height: 1080 };
        for (w, h, kbps) in [(1280, 720, 5000), (1600, 900, 8000), (1920, 1080, 10000)] {
            let mut e = HwEncoder::window(hwnd, src, w, h, 30, kbps).unwrap();
            let start = std::time::Instant::now();
            let (mut ms, mut out, mut bytes, mut biggest) = (Vec::new(), 0usize, 0usize, 0usize);
            while start.elapsed().as_secs() < 6 {
                let t = std::time::Instant::now();
                for f in e.encode(false).unwrap() {
                    out += 1;
                    bytes += f.data.len();
                    biggest = biggest.max(f.data.len());
                }
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            ms.sort_by(f64::total_cmp);
            println!("{w}x{h} {:.1} 格/秒 {:.1} Mbps 最大一格 {} KB encode 中位 {:.1} ms p95 {:.1} ms", out as f64 / 6.0, bytes as f64 * 8.0 / 6e6, biggest / 1024, ms[ms.len() / 2], ms[ms.len() * 95 / 100]);
        }
    }

    #[test]
    #[ignore]
    fn wgc_encode_timing() {
        use crate::hw_video::HwEncoder;
        let hwnd = super::wow_hwnd().expect("魔獸沒開");
        let src = crate::vision::Rect { left: 0, top: 0, width: 1920, height: 1080 };
        let mut e = HwEncoder::window(hwnd, src, 960, 540, 30, 2500).unwrap();
        let start = std::time::Instant::now();
        let (mut calls, mut out, mut spent) = (0u32, 0u32, 0f64);
        while start.elapsed().as_secs() < 3 {
            let t = std::time::Instant::now();
            out += e.encode(false).unwrap().len() as u32;
            spent += t.elapsed().as_secs_f64();
            calls += 1;
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        println!("呼叫 {calls} 次、出 {out} 格、每次 encode 平均 {:.1} ms", spent * 1000.0 / calls as f64);
    }
}
