//! Screenshot capture using Windows Graphics Capture API.
//!
//! All capture variants (full client area to file, full client area to buffer,
//! arbitrary sub-region to buffer) share one D3D11 pipeline: `capture_and_crop`.

use anyhow::{anyhow, Context, Result};
use chrono::Local;
use image::{ImageBuffer, Rgba};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::core::Interface;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

use super::window::{find_gakumas_window, get_client_area_info};

/// A rectangle to extract from the captured frame, in full-window coordinates
/// (i.e. including the client-area offset from the window's top-left).
pub(crate) struct CropBox {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Captures a screenshot of the gakumas.exe game window.
///
/// This function:
/// 1. Finds the game window
/// 2. Captures it via the shared D3D11 pipeline, cropped to the client area
///    (excluding title bar and borders)
/// 3. Saves as a PNG file with timestamp
/// 4. Copies the image to the system clipboard (best-effort: a clipboard
///    failure only logs a warning — the saved file is the product)
///
/// Returns the path to the saved screenshot file.
pub fn capture_gakumas() -> Result<PathBuf> {
    crate::log("Starting capture...");

    let hwnd = find_gakumas_window()?;
    crate::log(&format!("Window handle: {:?}", hwnd));

    let (client_rect, client_offset) = get_client_area_info(hwnd)?;
    let client_width = client_rect.right - client_rect.left;
    let client_height = client_rect.bottom - client_rect.top;
    crate::log(&format!(
        "Client area: {}x{} at offset ({}, {})",
        client_width, client_height, client_offset.x, client_offset.y
    ));

    let img = capture_and_crop(
        hwnd,
        CropBox {
            x: client_offset.x as u32,
            y: client_offset.y as u32,
            width: client_width as u32,
            height: client_height as u32,
        },
        true,
    )?;

    // Save to file
    crate::log("Saving image...");
    let timestamp = Local::now().format("%Y%m%d_%H%M%S");
    let filename = format!("gakumas_{}.png", timestamp);
    let path = crate::paths::get_screenshots_dir().join(&filename);

    img.save(&path)?;
    crate::log(&format!("Saved to {}", crate::paths::relative_display(&path)));

    match crate::gui::clipboard::copy_rgba_image(img.width(), img.height(), img.as_raw()) {
        Ok(()) => crate::log("Copied screenshot to clipboard"),
        Err(e) => crate::log(&format!(
            "Clipboard copy failed (screenshot still saved): {:#}",
            e
        )),
    }

    Ok(path)
}

/// Captures a screenshot of the specified game window and returns it as an ImageBuffer.
///
/// This is similar to `capture_gakumas` but:
/// - Takes an HWND parameter instead of finding the window
/// - Returns the image data instead of saving to file
/// - Does not log
pub fn capture_gakumas_to_buffer(hwnd: HWND) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    let (client_rect, client_offset) = get_client_area_info(hwnd)?;
    let client_width = client_rect.right - client_rect.left;
    let client_height = client_rect.bottom - client_rect.top;

    capture_and_crop(
        hwnd,
        CropBox {
            x: client_offset.x as u32,
            y: client_offset.y as u32,
            width: client_width as u32,
            height: client_height as u32,
        },
        false,
    )
}

/// Capture phases timed for the developer-mode performance monitor
/// ([`take_capture_stats`]): reusable-object setup (non-zero only when the
/// device/item cache is rebuilt), frame pool + session start, waiting for the
/// first frame (including a timed-out wait), copy/map/crop/unmap, and close.
const PHASES: usize = 5;

/// How long a capture waits for its session's first frame.
const FRAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Captures and timing since the previous [`take_capture_stats`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaptureStats {
    pub count: u64,
    pub total_micros: u64,
    /// Total microseconds per phase: setup, session, frame, copy, close.
    pub phase_micros: [u64; PHASES],
}

/// Statistics accumulated since the last [`take_capture_stats`]. One mutex for
/// the whole record, so a capture's count, total and phases are published and
/// taken together (separate atomics let a sample split one capture's numbers).
static STATS: std::sync::Mutex<CaptureStats> =
    std::sync::Mutex::new(CaptureStats { count: 0, total_micros: 0, phase_micros: [0; PHASES] });

/// Returns and resets the capture statistics (developer-mode performance monitor).
pub fn take_capture_stats() -> CaptureStats {
    std::mem::take(&mut *STATS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

/// Phase times of one capture request, accumulated locally and published with
/// its count when the request ends, so a sample never mixes half a capture.
#[derive(Default)]
struct PhaseTimes([u64; PHASES]);

impl PhaseTimes {
    fn add(&mut self, i: usize, since: std::time::Instant) {
        self.0[i] += since.elapsed().as_micros() as u64;
    }
}

/// The session produced no frame within [`FRAME_TIMEOUT`] (e.g. the window is
/// minimized). Fresh capture objects cannot fix this, so it is not retried.
#[derive(Debug)]
struct FrameTimeout;

impl std::fmt::Display for FrameTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Timeout waiting for frame")
    }
}

impl std::error::Error for FrameTimeout {}

/// The objects a capture needs that do not change between captures of the same
/// window: the D3D11 device and immediate context, its WinRT wrapper, and the
/// capture item for the window. Creating the device alone cost ~130 ms of a
/// ~190 ms capture, and doing it on every capture (about two per second during
/// a series) made captures slow down steadily inside the app
/// (docs/EXECPLAN_CUSTOM_OCR_MODEL.md M8), so they are created once and reused.
struct CaptureResources {
    hwnd: isize,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    d3d_device: windows::Graphics::DirectX::Direct3D11::IDirect3DDevice,
    item: GraphicsCaptureItem,
    /// Frame-pool size for the next capture. Starts at the item's size and
    /// follows the frames' content size, so a window resize is picked up
    /// (`GraphicsCaptureItem::Size` keeps reporting the size at creation).
    pool_size: windows::Graphics::SizeInt32,
}

// SAFETY: `CaptureResources` is only ever reached through the `RESOURCES`
// mutex, so no two threads use it at once. The D3D11 device is created without
// D3D11_CREATE_DEVICE_SINGLETHREADED, so it is free-threaded; the immediate
// context is not thread-safe but is only used while the mutex is held.
// `GraphicsCaptureItem` is documented as agile. The `IDirect3DDevice` wrapper
// from `CreateDirect3D11DeviceFromDXGIDevice` is not documented as agile, but
// every thread that captures is in the process's multithreaded apartment:
// `main` calls `RoInitialize(RO_INIT_MULTITHREADED)` before the GUI or tray
// starts, and the automation and hotkey threads initialize no apartment, so
// they are in the implicit MTA. Moving these objects between MTA threads is
// allowed. If a capture is ever made from an STA thread, revisit this.
// windows-rs marks the context `!Send` conservatively.
unsafe impl Send for CaptureResources {}

/// The cached capture objects. The mutex also serializes captures, which the
/// shared immediate context requires (captures can come from the automation
/// thread, the screenshot hotkey and the calibration tools). A capture holds it
/// for at most about one frame timeout (5 s) when the window produces no frames.
static RESOURCES: std::sync::Mutex<Option<CaptureResources>> = std::sync::Mutex::new(None);

/// Runs the Windows Graphics Capture pipeline for `hwnd` and returns the
/// sub-image described by `crop`.
///
/// The pipeline: (reuse or create) D3D11 device + capture item → new frame pool
/// → new capture session (cursor disabled) → wait for its first frame (5 s
/// timeout) → copy to a CPU-readable staging texture → map → per-pixel
/// BGRA→RGBA crop copy → unmap → close the frame, session and pool. Every
/// capture still starts its own session, so the frame it returns is current.
/// On a failure other than a frame timeout the cached objects are dropped and
/// the capture is retried once with fresh ones (device loss, a stale item); a
/// failed request always leaves the cache empty, so the next request rebuilds.
///
/// `verbose` gates all logging: brightness detection polls this several times a
/// second via `capture_region`, so only the interactive screenshot hotkey logs.
pub(crate) fn capture_and_crop(
    hwnd: HWND,
    crop: CropBox,
    verbose: bool,
) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    let started = std::time::Instant::now();
    let mut phases = PhaseTimes::default();
    let mut slot = RESOURCES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut result = capture_with(&mut slot, hwnd, &crop, verbose, &mut phases);
    if let Err(first) = &result {
        *slot = None;
        if first.downcast_ref::<FrameTimeout>().is_none() {
            crate::log(&format!("Capture failed ({first:#}); retrying with fresh capture objects"));
            result = capture_with(&mut slot, hwnd, &crop, verbose, &mut phases);
            if result.is_err() {
                *slot = None;
            }
        }
    }
    drop(slot);
    {
        let mut stats = STATS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        stats.count += 1;
        stats.total_micros += started.elapsed().as_micros() as u64;
        for (total, value) in stats.phase_micros.iter_mut().zip(phases.0) {
            *total += value;
        }
    }
    result
}

/// One capture with the cached objects in `slot`, creating them first when the
/// slot is empty or holds another window's item.
fn capture_with(
    slot: &mut Option<CaptureResources>,
    hwnd: HWND,
    crop: &CropBox,
    verbose: bool,
    phases: &mut PhaseTimes,
) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    let setup = std::time::Instant::now();
    if slot.as_ref().map_or(true, |r| r.hwnd != hwnd.0 as isize) {
        if verbose {
            crate::log("Creating D3D11 device and capture item...");
        }
        let (device, context) = create_d3d11_device()?;
        let d3d_device = create_direct3d_device(&device)?;
        let item = create_capture_item(hwnd, verbose)?;
        let pool_size = item.Size()?;
        *slot = Some(CaptureResources { hwnd: hwnd.0 as isize, device, context, d3d_device, item, pool_size });
    }
    phases.add(0, setup);
    let res = slot.as_mut().expect("capture resources were just created");
    let (img, content_size) = capture_frame(res, crop, verbose, phases)?;
    if content_size == res.pool_size {
        return Ok(img);
    }
    // The window changed size since the pool size was learned: capture again
    // with a pool that fits, so the frame is neither clipped nor padded.
    if verbose {
        crate::log(&format!(
            "Capture size changed to {}x{}; re-capturing",
            content_size.Width, content_size.Height
        ));
    }
    res.pool_size = content_size;
    let (img, again) = capture_frame(res, crop, verbose, phases)?;
    if again != res.pool_size {
        // Still resizing: the frame may be clipped or hold undefined pixels.
        res.pool_size = again;
        return Err(anyhow!("window size kept changing during capture ({}x{})", again.Width, again.Height));
    }
    Ok(img)
}

/// Opens a frame pool and session on `res`, takes the first frame, crops it,
/// and returns the image with the frame's content size. The pool (and the
/// session and event registration, once they exist) are closed on every path.
fn capture_frame(
    res: &CaptureResources,
    crop: &CropBox,
    verbose: bool,
    phases: &mut PhaseTimes,
) -> Result<(ImageBuffer<Rgba<u8>, Vec<u8>>, windows::Graphics::SizeInt32)> {
    let log_v = |msg: &str| {
        if verbose {
            crate::log(msg);
        }
    };
    if verbose {
        crate::log(&format!("Capture size: {}x{}", res.pool_size.Width, res.pool_size.Height));
    }

    let session_start = std::time::Instant::now();
    let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &res.d3d_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        res.pool_size,
    )?;
    let mut session = None;
    let mut token = None;
    let frame_arrived = Arc::new(AtomicBool::new(false));

    let result = (|| {
        // Stored at once so the cleanup below closes it on every later failure.
        let s = &*session.insert(frame_pool.CreateCaptureSession(&res.item)?);
        // Disable cursor capture to exclude cursor from screenshots
        s.SetIsCursorCaptureEnabled(false)?;
        let arrived = frame_arrived.clone();
        token = Some(frame_pool.FrameArrived(&TypedEventHandler::new(
            move |_pool: &Option<Direct3D11CaptureFramePool>, _| {
                arrived.store(true, Ordering::SeqCst);
                Ok(())
            },
        ))?);
        s.StartCapture()?;
        phases.add(1, session_start);
        log_v("Capture started, waiting for frame...");

        let frame_start = std::time::Instant::now();
        while !frame_arrived.load(Ordering::SeqCst) {
            if frame_start.elapsed() >= FRAME_TIMEOUT {
                phases.add(2, frame_start);
                return Err(anyhow::Error::new(FrameTimeout));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let frame = frame_pool.TryGetNextFrame()?;
        phases.add(2, frame_start);
        log_v("Got frame");

        let copy_start = std::time::Instant::now();
        let content = frame.ContentSize().map_err(anyhow::Error::from);
        let img = content.as_ref().ok().map(|_| copy_and_crop(res, &frame, crop, verbose));
        let _ = frame.Close();
        phases.add(3, copy_start);
        let content = content?;
        Ok((img.expect("copied when the content size was read")?, content))
    })();

    let close_start = std::time::Instant::now();
    if let Some(t) = token {
        let _ = frame_pool.RemoveFrameArrived(t);
    }
    if let Some(s) = &session {
        let _ = s.Close();
    }
    let _ = frame_pool.Close();
    phases.add(4, close_start);
    result
}

/// Copies the frame to a CPU-readable staging texture and extracts `crop` as RGBA.
fn copy_and_crop(
    res: &CaptureResources,
    frame: &windows::Graphics::Capture::Direct3D11CaptureFrame,
    crop: &CropBox,
    verbose: bool,
) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    let surface = frame.Surface()?;
    let access: windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess =
        surface.cast()?;
    let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };

    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };

    let staging_desc = D3D11_TEXTURE2D_DESC {
        Width: desc.Width,
        Height: desc.Height,
        MipLevels: 1,
        ArraySize: 1,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Usage: D3D11_USAGE_STAGING,
        BindFlags: Default::default(),
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: Default::default(),
    };
    let staging_texture = unsafe {
        let mut staging: Option<ID3D11Texture2D> = None;
        res.device.CreateTexture2D(&staging_desc, None, Some(&mut staging))?;
        staging.ok_or_else(|| anyhow!("Failed to create staging texture"))?
    };
    let staging_resource = staging_texture.cast::<ID3D11Resource>()?;
    unsafe {
        res.context.CopyResource(&staging_resource, &texture.cast::<ID3D11Resource>()?);
    }
    let mapped = unsafe {
        let mut mapped = Default::default();
        res.context.Map(&staging_resource, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        mapped
    };

    if verbose {
        crate::log(&format!(
            "Cropping from ({}, {}) size {}x{}",
            crop.x, crop.y, crop.width, crop.height
        ));
    }

    // Create image from mapped data (cropped to the requested box)
    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(crop.width, crop.height);
    let src_data = unsafe {
        std::slice::from_raw_parts(mapped.pData as *const u8, (mapped.RowPitch * desc.Height) as usize)
    };
    let row_pitch = mapped.RowPitch as usize;
    for y in 0..crop.height {
        let src_y = (crop.y + y) as usize;
        if src_y >= desc.Height as usize {
            break;
        }
        for x in 0..crop.width {
            let src_x = (crop.x + x) as usize;
            if src_x >= desc.Width as usize {
                break;
            }
            let offset = src_y * row_pitch + src_x * 4;
            // BGRA -> RGBA
            img.put_pixel(
                x,
                y,
                Rgba([src_data[offset + 2], src_data[offset + 1], src_data[offset], src_data[offset + 3]]),
            );
        }
    }

    unsafe {
        res.context.Unmap(&staging_resource, 0);
    }
    Ok(img)
}

/// Creates a Direct3D 11 device and immediate context.
///
/// The device is used for GPU-accelerated graphics operations.
/// The context is used to issue rendering commands.
fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;

    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }

    Ok((
        device.ok_or_else(|| anyhow!("Failed to create D3D11 device"))?,
        context.ok_or_else(|| anyhow!("Failed to create D3D11 context"))?,
    ))
}

/// Creates a WinRT Direct3D device wrapper from a D3D11 device.
///
/// This wrapper is required by the Windows Graphics Capture API.
fn create_direct3d_device(
    device: &ID3D11Device,
) -> Result<windows::Graphics::DirectX::Direct3D11::IDirect3DDevice> {
    let dxgi_device: windows::Win32::Graphics::Dxgi::IDXGIDevice = device.cast()?;
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device)? };
    inspectable
        .cast()
        .context("Failed to cast to IDirect3DDevice")
}

/// Creates a GraphicsCaptureItem for the specified window.
///
/// The capture item represents the window that will be captured.
fn create_capture_item(hwnd: HWND, verbose: bool) -> Result<GraphicsCaptureItem> {
    let class_name = windows::core::h!("Windows.Graphics.Capture.GraphicsCaptureItem");
    if verbose {
        crate::log("Getting activation factory...");
    }
    let interop: IGraphicsCaptureItemInterop = unsafe {
        windows::Win32::System::WinRT::RoGetActivationFactory(class_name)
            .context("Failed to get IGraphicsCaptureItemInterop")?
    };
    if verbose {
        crate::log("Got activation factory");
        crate::log(&format!("Creating capture item for window {:?}...", hwnd));
    }

    unsafe {
        interop
            .CreateForWindow(hwnd)
            .context("Failed to create capture item for window")
    }
}
