//! Screenshot capture using Windows Graphics Capture API.
//!
//! All capture variants (full client area to file, full client area to buffer,
//! arbitrary sub-region to buffer) share one D3D11 pipeline: `capture_and_crop`.
//! It takes frames from one long-lived capture session per window
//! (`docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md`): opening a new session for every
//! capture got steadily slower and kept memory the more sessions a process had
//! opened (17 → 60 ms and 73 → 212 MB over 60,000 captures).

use anyhow::{anyhow, Context, Result};
use chrono::Local;
use image::{ImageBuffer, Rgba};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::Interface;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

use super::freshness::{freshness, Freshness};
use super::hdr::{sdr_white_on_hdr_display, HdrToSdr};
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

    let img = capture_and_crop(hwnd, &|| client_area(hwnd), true)?;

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
    capture_and_crop(hwnd, &|| client_area(hwnd), false)
}

/// The whole client area (without title bar and borders).
fn client_area(hwnd: HWND) -> Result<CropBox> {
    let (client_rect, client_offset) = get_client_area_info(hwnd)?;
    Ok(CropBox {
        x: client_offset.x as u32,
        y: client_offset.y as u32,
        width: (client_rect.right - client_rect.left) as u32,
        height: (client_rect.bottom - client_rect.top) as u32,
    })
}

/// Capture phases timed for the developer-mode performance monitor
/// ([`take_capture_stats`]), in `perf_monitor.csv` column order: setup (creating
/// the device and capture item; non-zero only when the cache is rebuilt), session
/// (creating and starting the frame pool and session; likewise only on rebuild),
/// frame (waiting for a frame at or after the request, including a timed-out
/// wait), copy (copy/map/crop/unmap), and close (releasing the session when no
/// series holds it).
const PHASES: usize = 5;

/// How long a capture waits when the session has delivered no frame at all.
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a capture waits for a frame delivered at or after its request
/// before giving up on the session and opening a new one (D4). The game
/// delivers ~60 frames per second even on static screens, so a request
/// normally gets one within ~16 ms; 60,000 probe requests never waited 100 ms
/// (`docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md` M1).
const FRESH_LIMIT: Duration = Duration::from_millis(200);

/// How long a capture keeps reopening the session while its frames have another
/// size than the session (each try takes about 0.1 s).
const RESIZE_LIMIT: Duration = Duration::from_secs(2);

/// Frame-pool buffers: one held as "newest" by the frame-arrived handler, one free
/// for Windows to fill.
const POOL_BUFFERS: i32 = 2;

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
static STATS: Mutex<CaptureStats> =
    Mutex::new(CaptureStats { count: 0, total_micros: 0, phase_micros: [0; PHASES] });

/// Returns and resets the capture statistics (developer-mode performance monitor).
pub fn take_capture_stats() -> CaptureStats {
    std::mem::take(&mut *STATS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

/// Phase times of one capture request, accumulated locally and published with
/// its count when the request ends, so a sample never mixes half a capture.
#[derive(Default)]
struct PhaseTimes([u64; PHASES]);

impl PhaseTimes {
    fn add(&mut self, i: usize, since: Instant) {
        self.0[i] += since.elapsed().as_micros() as u64;
    }
}

/// The session produced no frame within [`FRAME_TIMEOUT`] (e.g. the window is
/// minimized). Fresh capture objects cannot fix this, so it is not retried.
/// (A session that has frames but delivers none newer than the request is a
/// different failure, retried with a new session: see [`FRESH_LIMIT`].)
#[derive(Debug)]
struct FrameTimeout;

impl std::fmt::Display for FrameTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Timeout waiting for frame")
    }
}

impl std::error::Error for FrameTimeout {}

/// Every session opened for a capture delivered frames of another size, for
/// [`RESIZE_LIMIT`]: the game keeps changing its window (the user cannot). Trying again at once
/// would not help, so it is not retried further.
#[derive(Debug)]
pub struct WindowSizeChanging {
    pub session: SizeInt32,
    pub frame: SizeInt32,
}

impl WindowSizeChanging {
    fn sizes(&self) -> String {
        format!(
            "session {}x{}, frame {}x{}",
            self.session.Width, self.session.Height, self.frame.Width, self.frame.Height
        )
    }
}

impl std::fmt::Display for WindowSizeChanging {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "window size kept changing during capture ({})", self.sizes())
    }
}

impl std::error::Error for WindowSizeChanging {}

/// The newest frame the session delivered, with its timestamp (100 ns units on
/// the `QueryPerformanceCounter` clock) and content size. Written by the
/// frame-arrived handler on a Windows thread-pool thread, read by captures.
struct NewestFrame {
    frame: Direct3D11CaptureFrame,
    time: i64,
    size: SizeInt32,
}

type NewestSlot = Arc<Mutex<Option<NewestFrame>>>;

/// Everything a capture of one window needs, created once and kept while a
/// series holds the session ([`hold_capture_session`]): the D3D11 device and
/// immediate context, the capture item for the window, and
/// one frame pool + session that keeps delivering frames into `newest`.
/// Creating the device alone cost ~130 ms (docs/EXECPLAN_CUSTOM_OCR_MODEL.md M8),
/// and a new session per capture slowed down steadily, so none of these is
/// recreated per capture.
struct CaptureResources {
    hwnd: isize,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// Kept for as long as the session that captures it.
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    arrived_token: windows::Foundation::EventRegistrationToken,
    newest: NewestSlot,
    /// The pool's frame size (the window's size when the session opened). A
    /// frame of another content size means the window was resized
    /// (`GraphicsCaptureItem::Size` keeps reporting the size at creation); the
    /// session is then reopened at the new size rather than the pool recreated,
    /// so no frame of the old pool can reach a capture.
    pool_size: SizeInt32,
    /// Set when the window is on an HDR display: the frames are then 16-bit
    /// float and go through this table (`hdr.rs`). Decided when the session
    /// opens, so switching HDR during a series takes effect with the next one.
    hdr: Option<HdrToSdr>,
}

impl Drop for CaptureResources {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.arrived_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
        if let Some(n) = self.newest.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = n.frame.Close();
        }
    }
}

// SAFETY: `CaptureResources` is only ever reached through the `RESOURCES`
// mutex, so no two threads use it at once. The D3D11 device is created without
// D3D11_CREATE_DEVICE_SINGLETHREADED, so it is free-threaded; the immediate
// context is not thread-safe but is only used while the mutex is held (the
// frame-arrived handler never touches it). `GraphicsCaptureItem` is documented
// as agile; the frame pool is created with `CreateFreeThreaded`, whose events
// and methods may be used from any thread; the session and the frames are WinRT
// objects created in the multithreaded apartment. The `IDirect3DDevice` wrapper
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
static RESOURCES: Mutex<Option<CaptureResources>> = Mutex::new(None);

/// How many [`CaptureSessionHold`]s exist. While it is zero, each capture
/// releases the session when it finishes, so nothing streams frames between
/// series.
static HOLDERS: AtomicUsize = AtomicUsize::new(0);

/// Whether the newest capture session is on an HDR display.
static ON_HDR_DISPLAY: AtomicBool = AtomicBool::new(false);

/// Whether the latest capture came from an HDR display, where Windows' Auto HDR
/// may have changed its brightness curve (`hdr.rs`).
pub fn captured_on_hdr_display() -> bool {
    ON_HDR_DISPLAY.load(Ordering::Relaxed)
}

/// Keeps the capture session open between captures while it lives (an
/// automation series holds one for its whole run); dropping the last one
/// releases the session, device and capture item.
pub struct CaptureSessionHold(());

/// Keeps the capture session open until the returned value is dropped.
/// Captures made while no hold exists open a session, take one frame and
/// release it again (one-shot captures: screenshot hotkey, calibration tools).
pub fn hold_capture_session() -> CaptureSessionHold {
    HOLDERS.fetch_add(1, Ordering::SeqCst);
    CaptureSessionHold(())
}

impl Drop for CaptureSessionHold {
    /// The last hold closes the session (and with it the capture border Windows
    /// may draw, and the frame copies into the pool). The count drops under the
    /// `RESOURCES` lock, so a hold taken meanwhile by another thread either
    /// keeps the count above zero or opens its session after this release —
    /// never has its session closed by this one.
    fn drop(&mut self) {
        let mut slot = RESOURCES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if HOLDERS.fetch_sub(1, Ordering::SeqCst) == 1 {
            *slot = None;
        }
    }
}

/// Runs the Windows Graphics Capture pipeline for `hwnd` and returns the
/// sub-image described by `crop`.
///
/// The pipeline: (reuse or create) device + capture item + frame pool + session
/// → wait for a frame delivered at or after this request (see
/// `freshness.rs`) → copy it to a CPU-readable staging texture → map →
/// per-pixel crop copy to 8-bit RGBA (from BGRA, or from 16-bit float on an
/// HDR display, `hdr.rs`) → unmap. The session stays open while a
/// [`CaptureSessionHold`] exists and is released after the capture otherwise.
/// `crop` is asked for just before the copy, so it fits the window as it is then.
/// On a failure other than a frame timeout or a window that keeps changing size
/// the cached objects are dropped and
/// the capture is retried once with fresh ones (device loss, a stale item, a
/// session that stopped delivering new frames); a failed request always leaves
/// the cache empty, so the next request rebuilds.
///
/// `verbose` gates all logging: brightness detection polls this several times a
/// second via `capture_region`, so only the interactive screenshot hotkey logs.
pub(crate) fn capture_and_crop(
    hwnd: HWND,
    crop: &dyn Fn() -> Result<CropBox>,
    verbose: bool,
) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    let started = Instant::now();
    let mut phases = PhaseTimes::default();
    let mut slot = RESOURCES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut result = capture_with(&mut slot, hwnd, crop, verbose, &mut phases);
    if let Err(first) = &result {
        *slot = None;
        let final_failure = first.is::<FrameTimeout>() || first.is::<WindowSizeChanging>();
        if !final_failure {
            crate::log(&format!("Capture failed ({first:#}); retrying with fresh capture objects"));
            result = capture_with(&mut slot, hwnd, crop, verbose, &mut phases);
            if result.is_err() {
                *slot = None;
            }
        }
    }
    if HOLDERS.load(Ordering::SeqCst) == 0 && slot.is_some() {
        let close = Instant::now();
        *slot = None;
        phases.add(4, close);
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
/// slot is empty or holds another window's.
fn capture_with(
    slot: &mut Option<CaptureResources>,
    hwnd: HWND,
    crop: &dyn Fn() -> Result<CropBox>,
    verbose: bool,
    phases: &mut PhaseTimes,
) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
    // Taken before any session is opened, so every frame of a session this
    // request opens is at or after it.
    let request = now_100ns();
    // Set by the first frame whose size is not its session's: when that was, and
    // the size of the newest such frame.
    let mut mismatch: Option<(Instant, SizeInt32)> = None;
    loop {
        if slot.as_ref().map_or(true, |r| r.hwnd != hwnd.0 as isize) {
            *slot = None;
            *slot = Some(open_session(hwnd, mismatch.map(|(_, size)| size), verbose, phases)?);
        }
        let res = slot.as_ref().expect("capture resources were just created");
        let wait = Instant::now();
        let waited = wait_for_fresh_frame(res, request);
        phases.add(2, wait);
        waited?;
        // Check the size and copy under one lock, so the frame copied is the
        // frame checked (the handler may replace the newest frame at any time,
        // only ever with a later one).
        let copy = Instant::now();
        let copied = {
            let newest = res.newest.lock().unwrap_or_else(|p| p.into_inner());
            let n = newest.as_ref().ok_or_else(|| anyhow!("frame vanished before copy"))?;
            if n.size == res.pool_size {
                Ok(crop().and_then(|c| copy_and_crop(res, &n.frame, &c, verbose)))
            } else {
                Err(WindowSizeChanging { session: res.pool_size, frame: n.size })
            }
        };
        phases.add(3, copy);
        match copied {
            Ok(img) => return img,
            // The window was resized, or Windows reports another size for it than
            // its frames have (#34): open a session of the frame's size. Its
            // frames are all after the request.
            Err(changing) => {
                let since = match mismatch {
                    Some((since, _)) => since,
                    None => {
                        crate::log(&format!(
                            "Capture size changed: {}; reopening the capture session",
                            changing.sizes()
                        ));
                        Instant::now()
                    }
                };
                if since.elapsed() >= RESIZE_LIMIT {
                    crate::log(&format!("Capture given up: {changing}"));
                    return Err(anyhow::Error::new(changing));
                }
                mismatch = Some((since, changing.frame));
                *slot = None;
            }
        }
    }
}

/// Waits until the newest delivered frame was delivered at or after `request`
/// (100 ns QPC units).
fn wait_for_fresh_frame(res: &CaptureResources, request: i64) -> Result<()> {
    let waiting = Instant::now();
    loop {
        let time = res.newest.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|n| n.time);
        match freshness(request, time, waiting.elapsed(), FRESH_LIMIT, FRAME_TIMEOUT) {
            Freshness::Use => return Ok(()),
            Freshness::Stale => {
                return Err(anyhow!(
                    "no frame newer than the request within {} ms",
                    FRESH_LIMIT.as_millis()
                ))
            }
            Freshness::TimedOut => return Err(anyhow::Error::new(FrameTimeout)),
            Freshness::Wait => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

/// Creates the device, capture item, frame pool and a started, borderless
/// capture session whose handler keeps the newest frame in `newest`.
///
/// The session takes frames of `size`, or of the size Windows reports for the
/// window when that is `None`.
fn open_session(
    hwnd: HWND,
    size: Option<SizeInt32>,
    verbose: bool,
    phases: &mut PhaseTimes,
) -> Result<CaptureResources> {
    let setup = Instant::now();
    if verbose {
        crate::log("Creating D3D11 device and capture item...");
    }
    let (device, context) = create_d3d11_device()?;
    let d3d_device = create_direct3d_device(&device)?;
    let item = create_capture_item(hwnd, verbose)?;
    let pool_size = match size {
        Some(size) => size,
        None => item.Size()?,
    };
    let white = sdr_white_on_hdr_display(hwnd).unwrap_or_else(|e| {
        crate::log(&format!("HDR state of the display unknown, capturing as SDR: {e:#}"));
        None
    });
    // One line per series or screenshot, none for one-shot polling captures.
    if let (Some(white), true) = (white, verbose || HOLDERS.load(Ordering::SeqCst) > 0) {
        crate::log(&format!("HDR display: capturing in 16-bit, SDR white {:.0} nits", white * 80.0));
    }
    let hdr = white.map(HdrToSdr::new);
    ON_HDR_DISPLAY.store(hdr.is_some(), Ordering::Relaxed);
    phases.add(0, setup);

    let start = Instant::now();
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &d3d_device,
        if hdr.is_some() {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            DirectXPixelFormat::B8G8R8A8UIntNormalized
        },
        POOL_BUFFERS,
        pool_size,
    )?;
    // Close the pool if anything below fails before `CaptureResources` owns it.
    let session = match pool.CreateCaptureSession(&item) {
        Ok(s) => s,
        Err(e) => {
            let _ = pool.Close();
            return Err(e.into());
        }
    };
    let newest: NewestSlot = Arc::new(Mutex::new(None));
    let handler_slot = newest.clone();
    let configured = (|| -> Result<windows::Foundation::EventRegistrationToken> {
        // Disable cursor capture to exclude cursor from screenshots.
        session.SetIsCursorCaptureEnabled(false)?;
        // An open session draws a capture border around the game window unless
        // told not to; this app may turn it off (measured in M1).
        if let Err(e) = session.SetIsBorderRequired(false) {
            crate::log(&format!("Capture border could not be turned off: {e}"));
        }
        let token = pool.FrameArrived(&TypedEventHandler::new(
            move |p: &Option<Direct3D11CaptureFramePool>, _| {
                if let Some(p) = p {
                    // Keep only the newest frame; closing the previous one
                    // returns its buffer to the pool.
                    while let Ok(frame) = p.TryGetNextFrame() {
                        let time = frame.SystemRelativeTime()?.Duration;
                        let size = frame.ContentSize()?;
                        let old = handler_slot
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .replace(NewestFrame { frame, time, size });
                        if let Some(old) = old {
                            let _ = old.frame.Close();
                        }
                    }
                }
                Ok(())
            },
        ))?;
        Ok(token)
    })();
    let arrived_token = match configured {
        Ok(t) => t,
        Err(e) => {
            let _ = session.Close();
            let _ = pool.Close();
            return Err(e);
        }
    };
    let res = CaptureResources {
        hwnd: hwnd.0 as isize,
        device,
        context,
        _item: item,
        pool,
        session,
        arrived_token,
        newest,
        pool_size,
        hdr,
    };
    // From here `res`'s Drop closes everything on failure.
    res.session.StartCapture()?;
    phases.add(1, start);
    if verbose {
        crate::log(&format!("Capture started: {}x{}", pool_size.Width, pool_size.Height));
    }
    Ok(res)
}

/// The current time in 100 ns units on the `QueryPerformanceCounter` clock, the
/// clock of `Direct3D11CaptureFrame::SystemRelativeTime`.
fn now_100ns() -> i64 {
    let (mut count, mut freq) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    (count as i128 * 10_000_000 / freq.max(1) as i128) as i64
}

/// Copies the frame to a CPU-readable staging texture and extracts `crop` as RGBA.
fn copy_and_crop(
    res: &CaptureResources,
    frame: &Direct3D11CaptureFrame,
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
    let pixel_bytes = if res.hdr.is_some() { 8 } else { 4 };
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
            let offset = src_y * row_pitch + src_x * pixel_bytes;
            let px = &src_data[offset..offset + pixel_bytes];
            let rgba = match &res.hdr {
                Some(table) => table.pixel(px),
                None => [px[2], px[1], px[0], px[3]], // BGRA -> RGBA
            };
            img.put_pixel(x, y, Rgba(rgba));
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

/// Live checks against the running game (ignored; open the game first). Not unit
/// tests: they need a real window and take seconds to minutes.
#[cfg(test)]
mod live_checks {
    use super::*;

    fn init() -> HWND {
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        find_gakumas_window().expect("game window (open the game first)")
    }

    fn private_mb() -> u64 {
        let mut pmc = windows::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS_EX::default();
        pmc.cb = std::mem::size_of_val(&pmc) as u32;
        unsafe {
            let _ = windows::Win32::System::ProcessStatus::GetProcessMemoryInfo(
                windows::Win32::System::Threading::GetCurrentProcess(),
                &mut pmc as *mut _ as *mut _,
                pmc.cb,
            );
        }
        (pmc.PrivateUsage / 1_048_576) as u64
    }

    fn skip_rect() -> crate::automation::config::RelativeRect {
        crate::automation::config::RelativeRect { x: 0.7, y: 0.78, width: 0.25, height: 0.08 }
    }

    /// One-shot vs held captures: correct sizes, the session released after a
    /// one-shot capture and after the hold ends, two threads capturing at once.
    #[test]
    #[ignore]
    fn capture_session_live_check() {
        let hwnd = init();
        let full = capture_gakumas_to_buffer(hwnd).expect("one-shot full capture");
        assert!(RESOURCES.lock().unwrap().is_none(), "one-shot capture must release the session");
        println!("LIVE one-shot full frame {}x{}", full.width(), full.height());

        let hold = hold_capture_session();
        take_capture_stats();
        let region = crate::capture::region::capture_region(hwnd, &skip_rect()).expect("held capture");
        for _ in 0..299 {
            crate::capture::region::capture_region(hwnd, &skip_rect()).expect("held capture");
        }
        assert!(RESOURCES.lock().unwrap().is_some(), "a held session stays open");
        let s = take_capture_stats();
        let ms = |v: u64| v as f64 / s.count as f64 / 1000.0;
        println!(
            "LIVE held: {} captures avg {:.1} ms [setup {:.1} session {:.1} frame {:.1} copy {:.1} close {:.1}], region {:?}",
            s.count, ms(s.total_micros), ms(s.phase_micros[0]), ms(s.phase_micros[1]),
            ms(s.phase_micros[2]), ms(s.phase_micros[3]), ms(s.phase_micros[4]), region.dimensions()
        );
        let raw = hwnd.0 as usize;
        let threads: Vec<_> = (0..2)
            .map(|_| {
                std::thread::spawn(move || {
                    let hwnd = HWND(raw as *mut core::ffi::c_void);
                    for _ in 0..50 {
                        crate::capture::region::capture_region(hwnd, &skip_rect()).expect("threaded capture");
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let again = capture_gakumas_to_buffer(hwnd).expect("held full capture");
        assert_eq!(again.dimensions(), full.dimensions());
        drop(hold);
        assert!(RESOURCES.lock().unwrap().is_none(), "dropping the last hold releases the session");
        println!("LIVE threads ok; session released after the hold");
    }

    /// What an HDR display does to captures (#25): prints the display's state and
    /// saves one capture to `GAKUMAS_HDR_OUT` (a PNG path). Run it on the same
    /// still screen with HDR off, then on, and compare the two pictures.
    #[test]
    #[ignore]
    fn hdr_capture_check() {
        let hwnd = init();
        let out = std::env::var("GAKUMAS_HDR_OUT").expect("set GAKUMAS_HDR_OUT");
        println!("HDR SDR white (units of 80 nits): {:?}", sdr_white_on_hdr_display(hwnd));
        let _hold = hold_capture_session();
        capture_gakumas_to_buffer(hwnd).expect("first capture");
        let started = Instant::now();
        for _ in 0..50 {
            capture_gakumas_to_buffer(hwnd).expect("held capture");
        }
        println!("HDR full capture avg {:.1} ms", started.elapsed().as_secs_f64() * 20.0);
        capture_gakumas_to_buffer(hwnd).expect("capture").save(&out).expect("save");
    }

    /// Captures a window of the test's own while it is resized every 40 ms for
    /// 3 s, then once it is still (#34). No game needed; a small window shows.
    /// A capture may only fail by giving up after [`RESIZE_LIMIT`], and the still
    /// window must be captured at its final size.
    #[test]
    #[ignore]
    fn capture_while_resizing_check() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, SetWindowPos, MSG, PM_REMOVE,
            SWP_NOMOVE, SWP_NOZORDER, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        }
        let (tx, rx) = std::sync::mpsc::channel::<usize>();
        let done = Arc::new(AtomicBool::new(false));
        let done2 = done.clone();
        let window = std::thread::spawn(move || unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!("capture resize check"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 400, 500, None, None, None, None,
            )
            .expect("test window");
            tx.send(hwnd.0 as usize).unwrap();
            let started = Instant::now();
            let mut n = 0;
            while !done2.load(Ordering::Relaxed) {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                if started.elapsed() < Duration::from_secs(3) {
                    n += 1;
                    let _ = SetWindowPos(hwnd, None, 0, 0, 400 + n % 50, 500 + n % 50, SWP_NOMOVE | SWP_NOZORDER);
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            let _ = DestroyWindow(hwnd);
        });
        let hwnd = HWND(rx.recv().unwrap() as *mut core::ffi::c_void);
        let hold = hold_capture_session();
        let started = Instant::now();
        let (mut ok, mut gave_up) = (0, 0);
        while started.elapsed() < Duration::from_millis(3500) {
            match capture_gakumas_to_buffer(hwnd) {
                Ok(_) => ok += 1,
                Err(e) if e.is::<WindowSizeChanging>() => gave_up += 1,
                Err(e) => println!("RESIZE other failure: {e:#}"),
            }
        }
        // Reopen: a still window sends no new frame to an open session.
        *RESOURCES.lock().unwrap() = None;
        let still = capture_gakumas_to_buffer(hwnd).expect("capture of the still window");
        let area = client_area(hwnd).unwrap();
        println!("RESIZE while resizing: {ok} captured, {gave_up} given up; still {:?}", still.dimensions());
        drop(hold);
        done.store(true, Ordering::Relaxed);
        window.join().unwrap();
        assert_eq!(still.dimensions(), (area.width, area.height));
        assert!(ok > 0, "no capture succeeded while resizing");
    }

    /// Many held captures: capture time and memory must stay flat (M1's comparison).
    /// `PROBE_N` captures (default 60,000), a line every `PROBE_BLOCK` (default 5,000).
    #[test]
    #[ignore]
    fn capture_long_run_probe() {
        let hwnd = init();
        let env = |name: &str, d: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let (n, block) = (env("PROBE_N", 60_000), env("PROBE_BLOCK", 5_000));
        let _hold = hold_capture_session();
        take_capture_stats();
        let started = Instant::now();
        for i in 1..=n {
            crate::capture::region::capture_region(hwnd, &skip_rect()).expect("capture");
            if i % block == 0 {
                let s = take_capture_stats();
                let ms = |v: u64| v as f64 / s.count as f64 / 1000.0;
                println!(
                    "LONGRUN {:6}: avg {:.1} ms [frame {:.1} copy {:.1}] private {} MB ({:.0} s)",
                    i, ms(s.total_micros), ms(s.phase_micros[2]), ms(s.phase_micros[3]),
                    private_mb(), started.elapsed().as_secs_f64()
                );
            }
        }
    }

    /// M3 investigation: run one suspected app component (`PROBE_SUSPECT` = `perf`
    /// for the developer-mode performance monitor sampled every 100 ms instead of
    /// every 10 s, `ocr` for the OCR models reading a fixture screenshot nonstop,
    /// `none` for a control) on its own thread while this thread makes held
    /// captures at ~5 per second, as detection does. Prints capture time and
    /// memory every `PROBE_REPORT_SECS` (default 60) for `PROBE_SECS` (default 900).
    #[test]
    #[ignore]
    fn suspect_stress_probe() {
        let hwnd = init();
        let env = |name: &str, d: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let suspect = std::env::var("PROBE_SUSPECT").unwrap_or_else(|_| "none".into());
        let (secs, report) = (env("PROBE_SECS", 900), env("PROBE_REPORT_SECS", 60));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let work = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (stop2, work2) = (stop.clone(), work.clone());
        let worker = match suspect.as_str() {
            "perf" => Some(std::thread::spawn(move || {
                let mut sampler = crate::perf_monitor::Sampler::new();
                while !stop2.load(Ordering::Relaxed) {
                    let _ = sampler.sample();
                    work2.fetch_add(1, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(100));
                }
            })),
            "ocr" => Some(std::thread::spawn(move || {
                crate::automation::config::init_config();
                let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
                let cfg: crate::automation::config::AutomationConfig =
                    serde_json::from_str(&std::fs::read_to_string(root.join("config.json")).unwrap()).unwrap();
                let regions = cfg.ocr_regions();
                let img = image::open(root.join("tests/fixtures/model_parity/720x1280_001_20260621_153829.png"))
                    .expect("fixture (git lfs pull)")
                    .to_rgba8();
                while !stop2.load(Ordering::Relaxed) {
                    crate::ocr::model::read_screenshot_model(&img, &regions).expect("ocr");
                    work2.fetch_add(1, Ordering::Relaxed);
                }
            })),
            "none" | "reopen" => None,
            other => panic!("unknown PROBE_SUSPECT {other}"),
        };
        let _hold = hold_capture_session();
        take_capture_stats();
        let started = Instant::now();
        let mut next = report;
        // Timed here too: the performance monitor's sampler takes (and resets)
        // the capture statistics itself.
        let (mut own_n, mut own_ms) = (0u64, 0f64);
        // `reopen`: drop the cached device, item, pool and session every
        // `PROBE_REOPEN_EVERY` captures (default 5), as the no-newer-frame retry does.
        let reopen_every = if suspect == "reopen" { env("PROBE_REOPEN_EVERY", 5) } else { 0 };
        let mut total_n = 0u64;
        while started.elapsed().as_secs() < secs {
            total_n += 1;
            if reopen_every > 0 && total_n % reopen_every == 0 {
                *RESOURCES.lock().unwrap() = None;
                work.fetch_add(1, Ordering::Relaxed);
            }
            let t = Instant::now();
            crate::capture::region::capture_region(hwnd, &skip_rect()).expect("capture");
            own_n += 1;
            own_ms += t.elapsed().as_secs_f64() * 1000.0;
            std::thread::sleep(Duration::from_millis(200));
            if started.elapsed().as_secs() >= next {
                next += report;
                let s = take_capture_stats();
                let ms = |v: u64| v as f64 / s.count.max(1) as f64 / 1000.0;
                println!(
                    "SUSPECT {suspect} {:5.0} s: timed {} captures avg {:.1} ms; stats {} captures avg {:.1} ms [frame {:.1} copy {:.1} setup {:.1}] suspect runs {} private {} MB",
                    started.elapsed().as_secs_f64(), own_n, own_ms / own_n.max(1) as f64, s.count, ms(s.total_micros), ms(s.phase_micros[2]),
                    ms(s.phase_micros[3]), ms(s.phase_micros[0]), work.load(Ordering::Relaxed), private_mb()
                );
                (own_n, own_ms) = (0, 0.0);
            }
        }
        stop.store(true, Ordering::Relaxed);
        if let Some(w) = worker {
            w.join().unwrap();
        }
    }
}
