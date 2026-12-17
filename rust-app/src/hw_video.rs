//! 顯示卡全程處理的 H.264 編碼：DXGI 截圖 → D3D11 影片處理器縮小並轉 NV12 → Media Foundation
//! 硬體編碼器（Intel Quick Sync 等）。畫面不經過 CPU，每格只要幾毫秒，也不和魔獸搶 CPU。
//!
//! 任何一步失敗都回 Err，由 [`crate::game_video`] 退回軟體編碼（OpenH264）。

use crate::vision::Rect;
use std::mem::ManuallyDrop;
use std::sync::Once;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{Interface, GUID, VARIANT};
use windows::Win32::Foundation::BOOL;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;

/// NV12 輸入輪替張數：編碼器還在讀上一張時，下一張寫到別張，避免畫面撕裂
const RING: usize = 4;

static MF_INIT: Once = Once::new();

pub struct HwEncoder {
    pub src: Rect,
    pub w: i32,
    pub h: i32,
    pub fps: u8,
    pub kbps: u16,
    /// 編碼器名稱（診斷用）
    pub name: String,
    _device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    /// None：測試模式，用程式產生的畫面
    dup: Option<IDXGIOutputDuplication>,
    out_rect: Rect,
    copy: ID3D11Texture2D,
    has_frame: bool,
    vctx: ID3D11VideoContext,
    vp: ID3D11VideoProcessor,
    in_view: ID3D11VideoProcessorInputView,
    ring: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    ring_at: usize,
    _mgr: IMFDXGIDeviceManager,
    mft: IMFTransform,
    events: IMFMediaEventGenerator,
    codec: Option<ICodecAPI>,
    provides_samples: bool,
    out_size: u32,
    need_input: u32,
    frame_no: i64,
    seq_header: Vec<u8>,
    /// 上傳模式：下一格要送進顯示卡的 BGRA
    upload: Option<Vec<u8>>,
    /// 測試模式：自己產生畫面
    test_pattern: bool,
    /// 視窗擷取（Windows.Graphics.Capture）：上蓋闔上也能用，全程在顯示卡
    wgc: Option<crate::wgc::WindowCapture>,
}

/// 一格編好的 H.264（Annex-B）
pub struct Encoded {
    pub data: Vec<u8>,
    pub key: bool,
}

fn err<E: std::fmt::Display>(what: &str) -> impl FnOnce(E) -> String + '_ {
    move |e| format!("{what}：{e}")
}

impl HwEncoder {
    pub fn new(src: Rect, w: i32, h: i32, fps: u8, kbps: u16) -> Result<Self, String> {
        Self::build(src, w, h, fps, kbps, true)
    }

    /// 直接擷取魔獸視窗（src 是視窗內容區的桌面座標，用來對齊點擊位置）
    pub fn window(hwnd: windows::Win32::Foundation::HWND, src: Rect, w: i32, h: i32, fps: u8, kbps: u16) -> Result<Self, String> {
        let mut e = Self::build(src, w, h, fps, kbps, false)?;
        e.wgc = Some(crate::wgc::WindowCapture::new(&e._device, hwnd)?);
        Ok(e)
    }

    /// 不截圖、由呼叫端上傳畫面（[`Self::encode_bgra`]）：DXGI 不能用（筆電上蓋闔上）時，
    /// GDI 截好的畫面一樣交給內顯編碼，CPU 只負責截圖
    pub fn uploader(w: i32, h: i32, fps: u8, kbps: u16) -> Result<Self, String> {
        Self::build(Rect { left: 0, top: 0, width: w, height: h }, w, h, fps, kbps, false)
    }

    /// 測試用：不截圖，改用程式產生的畫面（螢幕關著也能驗證縮圖與硬體編碼）
    #[cfg(test)]
    fn synthetic(w_src: i32, h_src: i32, w: i32, h: i32, fps: u8, kbps: u16) -> Result<Self, String> {
        let mut e = Self::build(Rect { left: 0, top: 0, width: w_src, height: h_src }, w, h, fps, kbps, false)?;
        e.test_pattern = true;
        Ok(e)
    }

    /// 上傳一張 BGRA（大小必須是建立時的 w×h）並編碼
    pub fn encode_bgra(&mut self, bgra: Vec<u8>, force_key: bool) -> Result<Vec<Encoded>, String> {
        if bgra.len() < (self.src.width * self.src.height * 4) as usize {
            return Err("上傳的畫面大小不符".to_owned());
        }
        self.upload = Some(bgra);
        self.encode(force_key)
    }

    fn build(src: Rect, w: i32, h: i32, fps: u8, kbps: u16, real: bool) -> Result<Self, String> {
        MF_INIT.call_once(|| unsafe {
            let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        });
        unsafe {
            let (adapter, output, out_rect) = if real {
                let (a, o, r) = find_output(src)?;
                (a, Some(o), r)
            } else {
                let f: IDXGIFactory1 = CreateDXGIFactory1().map_err(err("CreateDXGIFactory1"))?;
                (f.EnumAdapters1(0).map_err(err("找不到顯示卡"))?, None, src)
            };
            let mut device = None;
            let mut ctx = None;
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
            .map_err(err("建立 D3D11 裝置失敗"))?;
            let device: ID3D11Device = device.ok_or("D3D11 裝置為空")?;
            let ctx: ID3D11DeviceContext = ctx.ok_or("D3D11 內容為空")?;
            // Media Foundation 會從別的執行緒用同一個裝置
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let dup = match output {
                Some(o) => Some(
                    o.cast::<IDXGIOutput1>()
                        .map_err(err("IDXGIOutput1"))?
                        .DuplicateOutput(&device)
                        .map_err(err("DXGI 截圖被拒（螢幕關閉或筆電上蓋闔上時會這樣）"))?,
                ),
                None => None,
            };

            let copy = texture(&device, src.width as u32, src.height as u32, DXGI_FORMAT_B8G8R8A8_UNORM)?;

            // 影片處理器：縮小＋BGRA→NV12
            let vdev: ID3D11VideoDevice = device.cast().map_err(err("顯示卡不支援影片處理"))?;
            let vctx: ID3D11VideoContext = ctx.cast().map_err(err("ID3D11VideoContext"))?;
            let rate = DXGI_RATIONAL { Numerator: fps as u32, Denominator: 1 };
            let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: src.width as u32,
                InputHeight: src.height as u32,
                OutputFrameRate: rate,
                OutputWidth: w as u32,
                OutputHeight: h as u32,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };
            let vpe = vdev.CreateVideoProcessorEnumerator(&desc).map_err(err("影片處理器列舉"))?;
            let vp = vdev.CreateVideoProcessor(&vpe, 0).map_err(err("建立影片處理器"))?;
            let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
                },
            };
            let mut in_view = None;
            vdev.CreateVideoProcessorInputView(&copy, &vpe, &in_desc, Some(&mut in_view))
                .map_err(err("影片處理器輸入"))?;
            let in_view = in_view.ok_or("影片處理器輸入為空")?;
            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut ring = Vec::with_capacity(RING);
            for _ in 0..RING {
                let t = texture(&device, w as u32, h as u32, DXGI_FORMAT_NV12)?;
                let mut v = None;
                vdev.CreateVideoProcessorOutputView(&t, &vpe, &out_desc, Some(&mut v))
                    .map_err(err("影片處理器輸出"))?;
                ring.push((t, v.ok_or("影片處理器輸出為空")?));
            }
            vctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            vctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);

            // 硬體 H.264 編碼器
            let mut token = 0u32;
            let mut mgr = None;
            MFCreateDXGIDeviceManager(&mut token, &mut mgr).map_err(err("MFCreateDXGIDeviceManager"))?;
            let mgr: IMFDXGIDeviceManager = mgr.ok_or("裝置管理員為空")?;
            mgr.ResetDevice(&device, token).map_err(err("ResetDevice"))?;
            let (mft, name) = hardware_h264()?;
            let attrs = mft.GetAttributes().map_err(err("編碼器屬性"))?;
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).map_err(err("解鎖非同步編碼器"))?;
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr.as_raw() as usize)
                .map_err(err("編碼器接上顯示卡"))?;
            let codec: Option<ICodecAPI> = mft.cast().ok();
            if let Some(c) = &codec {
                // 峰值限制的可變位元率：畫面不動時少傳（省行動網路流量），動起來最多到設定值的 1.5 倍
                set_codec(c, &CODECAPI_AVEncCommonRateControlMode, VARIANT::from(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32));
                set_codec(c, &CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(kbps as u32 * 1000));
                set_codec(c, &CODECAPI_AVEncCommonMaxBitRate, VARIANT::from(kbps as u32 * 1500));
                set_codec(c, &CODECAPI_AVLowLatencyMode, VARIANT::from(true));
                set_codec(c, &CODECAPI_AVEncMPVGOPSize, VARIANT::from(fps as u32 * 2));
                set_codec(c, &CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32));
            }
            let size = ((w as u64) << 32) | h as u64;
            let frate = ((fps as u64) << 32) | 1;
            let out_t = MFCreateMediaType().map_err(err("MFCreateMediaType"))?;
            out_t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err("輸出類型"))?;
            out_t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(err("輸出類型"))?;
            out_t.SetUINT32(&MF_MT_AVG_BITRATE, kbps as u32 * 1000).map_err(err("位元率"))?;
            out_t.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(err("畫面大小"))?;
            out_t.SetUINT64(&MF_MT_FRAME_RATE, frate).map_err(err("每秒格數"))?;
            out_t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err("像素比例"))?;
            out_t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err("逐行"))?;
            out_t.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32).map_err(err("Profile"))?;
            mft.SetOutputType(0, &out_t, 0).map_err(err("編碼器不接受輸出格式"))?;
            let in_t = MFCreateMediaType().map_err(err("MFCreateMediaType"))?;
            in_t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err("輸入類型"))?;
            in_t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(err("輸入類型"))?;
            in_t.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(err("畫面大小"))?;
            in_t.SetUINT64(&MF_MT_FRAME_RATE, frate).map_err(err("每秒格數"))?;
            in_t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err("像素比例"))?;
            in_t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err("逐行"))?;
            mft.SetInputType(0, &in_t, 0).map_err(err("編碼器不接受 NV12 輸入"))?;
            let info = mft.GetOutputStreamInfo(0).map_err(err("輸出串流資訊"))?;
            let provides_samples = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
            let seq_header = sequence_header(&mft);
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).map_err(err("開始串流"))?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).map_err(err("開始串流"))?;
            let events: IMFMediaEventGenerator = mft.cast().map_err(err("編碼器事件"))?;
            Ok(Self {
                src,
                w,
                h,
                fps,
                kbps,
                name,
                _device: device,
                ctx,
                dup,
                out_rect,
                copy,
                has_frame: false,
                vctx,
                vp,
                in_view,
                ring,
                ring_at: 0,
                _mgr: mgr,
                mft,
                events,
                codec,
                provides_samples,
                out_size: info.cbSize.max((w * h) as u32),
                need_input: 0,
                frame_no: 0,
                seq_header,
                upload: None,
                test_pattern: false,
                wgc: None,
            })
        }
    }

    /// 截一格、送進編碼器，回傳這段時間編好的格（硬體編碼器有 1~2 格管線延遲，可能是 0 格或多格）
    pub fn encode(&mut self, force_key: bool) -> Result<Vec<Encoded>, String> {
        unsafe {
            self.capture()?;
            if !self.has_frame {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            self.pump(&mut out, Duration::ZERO)?;
            if self.need_input > 0 {
                let (tex, view) = &self.ring[self.ring_at];
                self.ring_at = (self.ring_at + 1) % RING;
                let stream = D3D11_VIDEO_PROCESSOR_STREAM {
                    Enable: BOOL(1),
                    pInputSurface: ManuallyDrop::new(Some(self.in_view.clone())),
                    ..Default::default()
                };
                let streams = [stream];
                let r = self.vctx.VideoProcessorBlt(&self.vp, view, 0, &streams);
                let [mut s] = streams;
                ManuallyDrop::drop(&mut s.pInputSurface);
                r.map_err(err("影片處理器縮圖失敗"))?;
                let buf = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, tex, 0, false)
                    .map_err(err("MFCreateDXGISurfaceBuffer"))?;
                if let Ok(b2) = buf.cast::<IMF2DBuffer>() {
                    if let Ok(len) = b2.GetContiguousLength() {
                        let _ = buf.SetCurrentLength(len);
                    }
                }
                let sample = MFCreateSample().map_err(err("MFCreateSample"))?;
                sample.AddBuffer(&buf).map_err(err("AddBuffer"))?;
                let dur = 10_000_000 / self.fps.max(1) as i64;
                let _ = sample.SetSampleTime(self.frame_no * dur);
                let _ = sample.SetSampleDuration(dur);
                self.frame_no += 1;
                if force_key {
                    if let Some(c) = &self.codec {
                        set_codec(c, &CODECAPI_AVEncVideoForceKeyFrame, VARIANT::from(1u32));
                    }
                }
                self.mft.ProcessInput(0, &sample, 0).map_err(err("送進編碼器失敗"))?;
                self.need_input -= 1;
                // 等一下下讓這格出來，減少延遲
                self.pump(&mut out, Duration::from_millis(12))?;
            }
            Ok(out)
        }
    }

    /// 拿最新桌面畫面；沒變化就沿用上一張
    unsafe fn capture(&mut self) -> Result<(), String> {
        if let Some(c) = self.wgc.as_mut() {
            if let Some((tex, cw, ch)) = c.latest()? {
                let (sw, sh) = (self.src.width, self.src.height);
                if cw < sw || ch < sh {
                    return Err("魔獸視窗大小改變".to_owned());
                }
                // 有視窗外框時：左右框一樣寬、上方多標題列
                let bx = ((cw - sw) / 2).max(0);
                let by = (ch - sh - bx).max(0);
                let b = D3D11_BOX {
                    left: bx as u32,
                    top: by as u32,
                    front: 0,
                    right: (bx + sw) as u32,
                    bottom: (by + sh) as u32,
                    back: 1,
                };
                self.ctx.CopySubresourceRegion(&self.copy, 0, 0, 0, 0, &tex, 0, Some(&b));
                self.has_frame = true;
            }
            return Ok(());
        }
        let Some(dup) = self.dup.clone() else {
            if let Some(px) = self.upload.take() {
                let w = self.src.width as u32;
                self.ctx.UpdateSubresource(&self.copy, 0, None, px.as_ptr().cast(), w * 4, 0);
                self.has_frame = true;
                return Ok(());
            }
            if !self.test_pattern {
                return Ok(());
            }
            // 測試畫面：每格換顏色的漸層
            let (w, h) = (self.src.width as usize, self.src.height as usize);
            let t = self.frame_no as usize;
            let px: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let (x, y) = (i % w, i / w);
                    [((x + t * 4) % 256) as u8, ((y + t * 2) % 256) as u8, (t * 8 % 256) as u8, 255]
                })
                .collect();
            self.ctx.UpdateSubresource(&self.copy, 0, None, px.as_ptr().cast(), (w * 4) as u32, 0);
            self.has_frame = true;
            return Ok(());
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        let wait = if self.has_frame { 0 } else { 100 };
        match dup.AcquireNextFrame(wait, &mut info, &mut res) {
            Ok(()) => {
                let r = (|| -> Result<(), String> {
                    let tex: ID3D11Texture2D = res.ok_or("DXGI 畫面為空")?.cast().map_err(err("轉型"))?;
                    let b = D3D11_BOX {
                        left: (self.src.left - self.out_rect.left) as u32,
                        top: (self.src.top - self.out_rect.top) as u32,
                        front: 0,
                        right: (self.src.left - self.out_rect.left + self.src.width) as u32,
                        bottom: (self.src.top - self.out_rect.top + self.src.height) as u32,
                        back: 1,
                    };
                    self.ctx.CopySubresourceRegion(&self.copy, 0, 0, 0, 0, &tex, 0, Some(&b));
                    Ok(())
                })();
                let _ = dup.ReleaseFrame();
                r?;
                self.has_frame = true;
                Ok(())
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => Ok(()),
            Err(e) => Err(format!("DXGI 截圖中斷：{e}")),
        }
    }

    /// 處理編碼器事件：記下可以送幾格、取出編好的格；最多等 wait
    unsafe fn pump(&mut self, out: &mut Vec<Encoded>, wait: Duration) -> Result<(), String> {
        let until = Instant::now() + wait;
        let start_len = out.len();
        loop {
            match self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                Ok(ev) => {
                    let t = ev.GetType().map_err(err("編碼器事件"))?;
                    if t == METransformNeedInput.0 as u32 {
                        self.need_input += 1;
                    } else if t == METransformHaveOutput.0 as u32 {
                        if let Some(e) = self.take_output()? {
                            out.push(e);
                        }
                    }
                }
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                    if out.len() > start_len || Instant::now() >= until {
                        return Ok(());
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                Err(e) => return Err(format!("編碼器事件：{e}")),
            }
        }
    }

    unsafe fn take_output(&mut self) -> Result<Option<Encoded>, String> {
        let own = if self.provides_samples {
            None
        } else {
            let s = MFCreateSample().map_err(err("MFCreateSample"))?;
            let b = MFCreateMemoryBuffer(self.out_size).map_err(err("MFCreateMemoryBuffer"))?;
            s.AddBuffer(&b).map_err(err("AddBuffer"))?;
            Some(s)
        };
        let mut db = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: ManuallyDrop::new(own),
            dwStatus: 0,
            pEvents: ManuallyDrop::new(None),
        }];
        let mut status = 0u32;
        let r = self.mft.ProcessOutput(0, &mut db, &mut status);
        let [mut d] = db;
        let sample = ManuallyDrop::take(&mut d.pSample);
        ManuallyDrop::drop(&mut d.pEvents);
        match r {
            Ok(()) => {}
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                // 編碼器要求重新確認輸出格式
                if let Ok(t) = self.mft.GetOutputAvailableType(0, 0) {
                    let _ = self.mft.SetOutputType(0, &t, 0);
                }
                self.seq_header = sequence_header(&self.mft);
                return Ok(None);
            }
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
            Err(e) => return Err(format!("取出編碼結果失敗：{e}")),
        }
        let Some(sample) = sample else { return Ok(None) };
        let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
        let buf = sample.ConvertToContiguousBuffer().map_err(err("ConvertToContiguousBuffer"))?;
        let mut p = std::ptr::null_mut();
        let mut len = 0u32;
        buf.Lock(&mut p, None, Some(&mut len)).map_err(err("Lock"))?;
        let mut data = std::slice::from_raw_parts(p, len as usize).to_vec();
        let _ = buf.Unlock();
        if key && !has_sps(&data) && !self.seq_header.is_empty() {
            let mut v = self.seq_header.clone();
            v.extend_from_slice(&data);
            data = v;
        }
        Ok(Some(Encoded { data, key }))
    }
}

impl Drop for HwEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(s) = self.mft.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
        }
    }
}

/// 串流期間要求螢幕保持開啟：螢幕關掉時 DXGI 截圖會被拒（存取被拒），只能退回慢的 GDI。
/// 只影響呼叫的執行緒；`false` 取消要求。
pub fn keep_display_on(on: bool) {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
    unsafe {
        if on {
            SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        } else {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

unsafe fn set_codec(c: &ICodecAPI, key: &GUID, v: VARIANT) {
    let _ = c.SetValue(key, &v);
}

unsafe fn texture(dev: &ID3D11Device, w: u32, h: u32, fmt: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT) -> Result<ID3D11Texture2D, String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: fmt,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut t = None;
    dev.CreateTexture2D(&desc, None, Some(&mut t)).map_err(err("建立顯示卡貼圖"))?;
    t.ok_or_else(|| "顯示卡貼圖為空".to_owned())
}

/// 找包含 src 的螢幕（DXGI 只能截單一螢幕）
unsafe fn find_output(src: Rect) -> Result<(windows::Win32::Graphics::Dxgi::IDXGIAdapter1, windows::Win32::Graphics::Dxgi::IDXGIOutput, Rect), String> {
    let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(err("CreateDXGIFactory1"))?;
    let mut ai = 0;
    while let Ok(adapter) = factory.EnumAdapters1(ai) {
        let mut oi = 0;
        while let Ok(output) = adapter.EnumOutputs(oi) {
            if let Ok(d) = output.GetDesc() {
                let r = d.DesktopCoordinates;
                let o = Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top };
                if o.contains_rect(src) {
                    return Ok((adapter, output, o));
                }
            }
            oi += 1;
        }
        ai += 1;
    }
    Err("魔獸視窗跨在兩個螢幕上，DXGI 無法截圖".to_owned())
}

/// 找第一個硬體 H.264 編碼器
unsafe fn hardware_h264() -> Result<(IMFTransform, String), String> {
    let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut n = 0u32;
    MFTEnumEx(
        MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        Some(&input),
        Some(&output),
        &mut list,
        &mut n,
    )
    .map_err(err("列舉硬體編碼器失敗"))?;
    if list.is_null() || n == 0 {
        return Err("找不到硬體 H.264 編碼器".to_owned());
    }
    let acts: Vec<Option<IMFActivate>> = (0..n as usize).map(|i| std::ptr::read(list.add(i))).collect();
    CoTaskMemFree(Some(list as *const _));
    let mut last = String::from("找不到硬體 H.264 編碼器");
    for a in acts.into_iter().flatten() {
        let name = friendly_name(&a);
        match a.ActivateObject::<IMFTransform>() {
            Ok(t) => return Ok((t, name)),
            Err(e) => last = format!("{name} 無法啟用：{e}"),
        }
    }
    Err(last)
}

unsafe fn friendly_name(a: &IMFActivate) -> String {
    let mut p = windows::core::PWSTR::null();
    let mut len = 0u32;
    if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut len).is_ok() && !p.is_null() {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        return s;
    }
    "硬體編碼器".to_owned()
}

/// 輸出格式裡的 SPS/PPS（有些編碼器關鍵格不會自帶，要自己補在前面）
unsafe fn sequence_header(mft: &IMFTransform) -> Vec<u8> {
    let Ok(t) = mft.GetOutputCurrentType(0) else { return Vec::new() };
    let Ok(n) = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else { return Vec::new() };
    let mut v = vec![0u8; n as usize];
    if t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut v, None).is_err() {
        return Vec::new();
    }
    v
}

/// Annex-B 位元流裡有沒有 SPS（NAL 類型 7）
pub fn has_sps(data: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            if data[i + 3] & 0x1F == 7 {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sps_after_start_code() {
        assert!(has_sps(&[0, 0, 0, 1, 0x67, 1, 2]));
        assert!(has_sps(&[0, 0, 1, 0x65, 9, 0, 0, 1, 0x27]));
        assert!(!has_sps(&[0, 0, 0, 1, 0x65, 0x67]));
    }

    /// 不截圖、只測顯示卡縮圖＋硬體編碼（cargo test --release hw_encode_smoke -- --ignored --nocapture）
    #[test]
    #[ignore]
    fn hw_encode_smoke() {
        let mut e = match HwEncoder::synthetic(1920, 1080, 960, 540, 30, 2500) {
            Ok(e) => e,
            Err(msg) => {
                println!("內顯編碼器無法建立：{msg}");
                return;
            }
        };
        let t = Instant::now();
        let (mut frames, mut bytes, mut keys, mut sps, mut enc_ms) = (0, 0, 0, false, 0f64);
        for i in 0..90 {
            let a = Instant::now();
            for f in e.encode(i == 45).expect("encode") {
                frames += 1;
                bytes += f.data.len();
                keys += usize::from(f.key);
                sps |= has_sps(&f.data);
            }
            enc_ms += a.elapsed().as_secs_f64() * 1000.0;
            thread::sleep(Duration::from_millis(33));
        }
        println!(
            "{}（測試畫面）：送進 90 格 → 出來 {frames} 格、{keys} 個關鍵格、SPS {}，{} KB，每格處理 {:.1} ms，共 {:.1} 秒",
            e.name,
            if sps { "有" } else { "無" },
            bytes / 1024,
            enc_ms / 90.0,
            t.elapsed().as_secs_f64()
        );
    }

    /// 實機測試：cargo test --release hw_smoke -- --ignored --nocapture
    #[test]
    #[ignore]
    fn hw_smoke() {
        let (sw, sh) = unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SetProcessDPIAware, SM_CXSCREEN, SM_CYSCREEN};
            let _ = SetProcessDPIAware();
            (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
        };
        let src = Rect { left: 0, top: 0, width: sw, height: sh };
        keep_display_on(true);
        thread::sleep(Duration::from_secs(2));
        let mut e = match HwEncoder::new(src, 960, 540, 30, 2500) {
            Ok(e) => e,
            Err(msg) => {
                println!("內顯編碼器無法建立：{msg}");
                return;
            }
        };
        let t = Instant::now();
        let (mut frames, mut bytes, mut keys, mut sps) = (0, 0, 0, false);
        for i in 0..90 {
            for f in e.encode(i == 45).expect("encode") {
                frames += 1;
                bytes += f.data.len();
                keys += usize::from(f.key);
                sps |= has_sps(&f.data);
            }
            thread::sleep(Duration::from_millis(33));
        }
        println!(
            "{}：90 格送進 → 出來 {frames} 格、{keys} 個關鍵格、SPS {}，{} KB，平均每格 {:.1} ms（含 33 ms 等待）",
            e.name,
            if sps { "有" } else { "無" },
            bytes / 1024,
            t.elapsed().as_secs_f64() * 1000.0 / 90.0
        );
    }
}
