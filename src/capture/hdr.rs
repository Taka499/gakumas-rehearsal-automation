//! Reading a window on an HDR display (#25).
//!
//! On an HDR display Windows composes the desktop in linear light where 1.0 is
//! 80 nits, and shows ordinary (SDR) white at the brightness the user chose,
//! typically 200-300 nits, so at 2.5-4.0. An 8-bit capture of an ordinary window
//! is scaled back by Windows, but with Auto HDR on the game's own output is HDR,
//! and an 8-bit capture clips it at 1.0: most of the picture turns white, and
//! neither the button detection nor the OCR works on it. A window on an HDR
//! display is therefore captured in 16-bit float, divided by the SDR white
//! level, and only then converted to 8 bits.
//!
//! Measured on Windows 11 with SDR white at 240 nits: an ordinary window comes
//! out identical to a capture with HDR off. With Auto HDR its own curve stays in
//! the picture (mid-tones 1.25 times brighter, white 1.93 times and clipped);
//! the start button then matches its reference at 0.90, against 0.40 for an
//! 8-bit capture and 0.99 with HDR off.

use anyhow::{anyhow, Result};
use windows::core::Interface;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONEAREST};

/// SDR white on the HDR display showing `hwnd`, in units of 80 nits (the value
/// a white SDR pixel has in a 16-bit float capture), or `None` when the window
/// is on a display that is not in HDR mode.
pub fn sdr_white_on_hdr_display(hwnd: HWND) -> Result<Option<f32>> {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    match hdr_display_name(monitor)? {
        Some(device) => Ok(Some(sdr_white_level(&device)?)),
        None => Ok(None),
    }
}

/// The GDI device name (`\\.\DISPLAY1`) of `monitor` if it is in HDR mode.
/// The colour space is asked of DXGI because the display-config "advanced
/// colour enabled" bit is also set for SDR displays with colour management.
fn hdr_display_name(monitor: HMONITOR) -> Result<Option<[u16; 32]>> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut a = 0;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            a += 1;
            let mut o = 0;
            while let Ok(output) = adapter.EnumOutputs(o) {
                o += 1;
                let desc = output.cast::<IDXGIOutput6>()?.GetDesc1()?;
                if desc.Monitor == monitor {
                    let hdr = desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
                    return Ok(hdr.then_some(desc.DeviceName));
                }
            }
        }
    }
    Err(anyhow!("the game window's display was not found"))
}

/// The SDR white level of the display with GDI name `device`, in units of 80 nits.
fn sdr_white_level(device: &[u16; 32]) -> Result<f32> {
    unsafe {
        let (mut n_paths, mut n_modes) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n_paths, &mut n_modes).ok()?;
        let mut paths = vec![Default::default(); n_paths as usize];
        let mut modes = vec![Default::default(); n_modes as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut n_paths,
            paths.as_mut_ptr(),
            &mut n_modes,
            modes.as_mut_ptr(),
            None,
        )
        .ok()?;
        for path in &paths[..n_paths as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0
                || source.viewGdiDeviceName != *device
            {
                continue;
            }
            let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                    size: std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            let rc = DisplayConfigGetDeviceInfo(&mut white.header);
            if rc != 0 || white.SDRWhiteLevel == 0 {
                return Err(anyhow!("SDR white level unavailable (code {rc})"));
            }
            return Ok(white.SDRWhiteLevel as f32 / 1000.0);
        }
    }
    Err(anyhow!("no active display path for the game window's display"))
}

/// Converts the channels of a 16-bit float capture to 8 bits: a table over all
/// 65,536 half-float bit patterns, built once per capture session.
pub struct HdrToSdr(Vec<u8>);

impl HdrToSdr {
    /// `white` is what [`sdr_white_on_hdr_display`] returned.
    pub fn new(white: f32) -> Self {
        Self((0..=u16::MAX).map(|bits| encode_srgb(half_to_f32(bits) / white)).collect())
    }

    /// One RGBA pixel of eight little-endian bytes. The window is opaque.
    pub fn pixel(&self, px: &[u8]) -> [u8; 4] {
        let channel = |i: usize| self.0[u16::from_le_bytes([px[i], px[i + 1]]) as usize];
        [channel(0), channel(2), channel(4), 255]
    }
}

/// Linear light (1.0 = white) to an 8-bit sRGB value; out-of-range light is clipped.
pub fn encode_srgb(linear: f32) -> u8 {
    // `max` also turns NaN into 0.
    let l = linear.max(0.0).min(1.0);
    let v = if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0).round() as u8
}

/// IEEE 754 half-precision bits to `f32`.
fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let exponent = i32::from(bits >> 10 & 0x1f);
    let fraction = f32::from(bits & 0x3ff) / 1024.0;
    sign * match exponent {
        0 => fraction * 2f32.powi(-14),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + fraction) * 2f32.powi(e - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nearest half-float to a positive normal value, for building pixels.
    fn half(v: f32) -> u16 {
        (0..0x7c00u16).min_by(|&a, &b| {
            (half_to_f32(a) - v).abs().total_cmp(&(half_to_f32(b) - v).abs())
        })
        .unwrap()
    }

    fn decode_srgb(v: u8) -> f32 {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }

    #[test]
    fn half_floats_decode() {
        for (bits, want) in [(0x0000, 0.0), (0x3c00, 1.0), (0x4000, 2.0), (0xc000, -2.0), (0x3555, 0.333_251_95), (0x0001, 5.960_464_5e-8)] {
            assert_eq!(half_to_f32(bits), want, "{bits:#06x}");
        }
        assert!(half_to_f32(0x7c00).is_infinite() && half_to_f32(0x7e00).is_nan());
    }

    #[test]
    fn sdr_pixels_come_back_at_any_white_level() {
        for white in [1.0, 2.5, 3.75, 6.0] {
            let table = HdrToSdr::new(white);
            for v in (0..=255u8).step_by(5) {
                let px: Vec<u8> = [v, 255 - v, 128, 0]
                    .iter()
                    .flat_map(|&c| half(decode_srgb(c) * white).to_le_bytes())
                    .collect();
                assert_eq!(table.pixel(&px), [v, 255 - v, 128, 255], "white {white}");
            }
        }
    }

    #[test]
    fn light_outside_the_sdr_range_is_clipped() {
        let table = HdrToSdr::new(2.5);
        let at = |bits: u16| table.0[bits as usize];
        // Brighter than white, infinite, negative (a colour outside sRGB), NaN.
        assert_eq!([at(half(9.0)), at(0x7c00), at(0xbc00), at(0x7e00)], [255, 255, 0, 0]);
    }
}
