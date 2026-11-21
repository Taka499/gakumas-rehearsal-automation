//! Developer-mode performance monitor (docs/EXECPLAN_CUSTOM_OCR_MODEL.md, D22).
//!
//! Started at launch when `developer_mode` is on. Every [`INTERVAL`] a background
//! thread samples system and app health and appends one line to
//! `logs/perf_monitor.csv`, so a slowdown can be matched afterwards to what was
//! running. It was added after a long series where every window except the
//! mouse cursor redrew at a few frames per second: the symptom of a starved
//! desktop compositor (DWM), which the hardware cursor bypasses.
//!
//! Per sample: system CPU, memory load and commit; the app's CPU, private
//! bytes, working set, handles, GDI/USER objects; DWM's CPU; how long
//! `DwmFlush` blocks (it returns at the compositor's next present, so a starved
//! compositor shows up as a long flush); the compositor's frame counter; the
//! three processes using the most CPU; and whether automation is running.
//! When the flush stalls, a `PERF:` warning also goes to the active log (the
//! session log during a run), at most once a minute.
//!
//! Sampling is pure Win32 calls (no PowerShell, no PDH) and costs a few
//! milliseconds per interval. The formatting and arithmetic are pure functions,
//! unit-tested; the Win32 reads live in [`Sampler`].

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetActiveProcessorCount, GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GetProcessTimes,
    GetSystemTimes, OpenProcess, ALL_PROCESSOR_GROUPS, GR_GDIOBJECTS, GR_USEROBJECTS,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Sampling period.
pub const INTERVAL: Duration = Duration::from_secs(10);
/// File name under the logs folder.
pub const FILE_NAME: &str = "perf_monitor.csv";
/// Rotated at launch above this size (one `.1` generation kept), like the central log.
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// A `DwmFlush` slower than this (ms) means the compositor is not keeping up;
/// a healthy one presents every refresh (~7–17 ms).
pub const FLUSH_WARN_MS: f64 = 100.0;
/// Number of `DwmFlush` calls per sample.
const FLUSH_PROBES: usize = 5;

/// The CSV header (one line per sample).
pub const HEADER: &str = "timestamp,automation_running,iteration,sys_cpu_pct,mem_load_pct,avail_mb,commit_used_mb,commit_limit_mb,\
app_cpu_pct,app_private_mb,app_ws_mb,app_handles,app_gdi,app_user,dwm_cpu_pct,\
dwm_flush_ms_median,dwm_flush_ms_max,dwm_frames,top1,top2,top3";

/// One sample, already reduced to display units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub timestamp: String,
    pub automation_running: bool,
    pub iteration: u32,
    pub sys_cpu_pct: f64,
    pub mem_load_pct: u32,
    pub avail_mb: u64,
    pub commit_used_mb: u64,
    pub commit_limit_mb: u64,
    pub app_cpu_pct: f64,
    pub app_private_mb: u64,
    pub app_ws_mb: u64,
    pub app_handles: u32,
    pub app_gdi: u32,
    pub app_user: u32,
    pub dwm_cpu_pct: f64,
    pub flush_ms_median: f64,
    pub flush_ms_max: f64,
    /// Frames the compositor composed since the previous sample.
    pub dwm_frames: u64,
    /// `name:pid:cpu%` of the busiest processes, most first.
    pub top: Vec<String>,
}

/// CPU share of the whole machine: `busy` 100-ns units over `wall` 100-ns
/// units on `cores` logical processors, as a percentage (0 when no time passed).
pub fn cpu_percent(busy: u64, wall: u64, cores: u32) -> f64 {
    if wall == 0 || cores == 0 {
        return 0.0;
    }
    busy as f64 * 100.0 / (wall as f64 * cores as f64)
}

/// System CPU from `GetSystemTimes` deltas (kernel time includes idle time).
pub fn system_cpu_percent(idle: u64, kernel: u64, user: u64) -> f64 {
    let total = kernel + user;
    if total == 0 {
        return 0.0;
    }
    (total.saturating_sub(idle)) as f64 * 100.0 / total as f64
}

/// Median and maximum of the flush timings (0, 0 when empty).
pub fn median_max(values: &[f64]) -> (f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    (v[v.len() / 2], v[v.len() - 1])
}

/// The `n` entries with the largest CPU share, formatted `name:pid:pct`.
pub fn top_n(mut usage: Vec<(String, u32, f64)>, n: usize) -> Vec<String> {
    usage.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    usage.into_iter().take(n).map(|(name, pid, pct)| format!("{name}:{pid}:{pct:.1}")).collect()
}

/// One CSV line (no newline). Process names contain no commas on Windows.
pub fn format_line(s: &Sample) -> String {
    let top = |i: usize| s.top.get(i).cloned().unwrap_or_default();
    format!(
        "{},{},{},{:.1},{},{},{},{},{:.1},{},{},{},{},{},{:.1},{:.1},{:.1},{},{},{},{}",
        s.timestamp, s.automation_running as u8, s.iteration, s.sys_cpu_pct, s.mem_load_pct, s.avail_mb,
        s.commit_used_mb, s.commit_limit_mb, s.app_cpu_pct, s.app_private_mb, s.app_ws_mb, s.app_handles,
        s.app_gdi, s.app_user, s.dwm_cpu_pct, s.flush_ms_median, s.flush_ms_max, s.dwm_frames,
        top(0), top(1), top(2),
    )
}

/// The `PERF:` warning for a stalled compositor, or None when healthy.
pub fn stall_warning(s: &Sample) -> Option<String> {
    (s.flush_ms_max > FLUSH_WARN_MS).then(|| {
        format!(
            "PERF: desktop compositor stalled — DwmFlush max {:.0} ms (median {:.0}); sys CPU {:.0}%, app CPU {:.1}%, DWM CPU {:.1}%, avail {} MB, top: {}",
            s.flush_ms_max,
            s.flush_ms_median,
            s.sys_cpu_pct,
            s.app_cpu_pct,
            s.dwm_cpu_pct,
            s.avail_mb,
            s.top.join(" ")
        )
    })
}

fn ft(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

/// Busy (kernel + user) time of a process in 100-ns units.
fn process_busy(h: HANDLE) -> Option<u64> {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) }.ok()?;
    Some(ft(k) + ft(u))
}

/// Holds the previous readings the deltas are computed from.
pub struct Sampler {
    cores: u32,
    last_wall: Instant,
    last_sys: (u64, u64, u64),
    last_app: u64,
    /// pid → (exe name, busy time) from the previous sample.
    last_procs: HashMap<u32, (String, u64)>,
    last_dwm_frame: u64,
}

impl Sampler {
    pub fn new() -> Self {
        let mut s = Self {
            cores: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1),
            last_wall: Instant::now(),
            last_sys: (0, 0, 0),
            last_app: 0,
            last_procs: HashMap::new(),
            last_dwm_frame: 0,
        };
        let _ = s.sample(); // prime the deltas
        s
    }

    fn system_times() -> (u64, u64, u64) {
        let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        match unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) } {
            Ok(()) => (ft(i), ft(k), ft(u)),
            Err(_) => (0, 0, 0),
        }
    }

    /// Busy times of every process this (elevated) app can open.
    fn process_times() -> HashMap<u32, (String, u64)> {
        let mut out = HashMap::new();
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
        while ok {
            let pid = entry.th32ProcessID;
            if pid != 0 {
                if let Ok(h) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                    if let Some(busy) = process_busy(h) {
                        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                        out.insert(pid, (String::from_utf16_lossy(&entry.szExeFile[..len]), busy));
                    }
                    let _ = unsafe { CloseHandle(h) };
                }
            }
            ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
        }
        let _ = unsafe { CloseHandle(snap) };
        out
    }

    fn flush_timings() -> Vec<f64> {
        (0..FLUSH_PROBES)
            .filter_map(|_| {
                let t = Instant::now();
                unsafe { DwmFlush() }.ok().map(|_| t.elapsed().as_secs_f64() * 1000.0)
            })
            .collect()
    }

    fn dwm_frame() -> u64 {
        let mut info = DWM_TIMING_INFO { cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
        match unsafe { DwmGetCompositionTimingInfo(None, &mut info) } {
            Ok(()) => info.cFrame,
            Err(_) => 0,
        }
    }

    /// Takes one sample (deltas since the previous call).
    pub fn sample(&mut self) -> Sample {
        let now = Instant::now();
        let wall = (now - self.last_wall).as_nanos() as u64 / 100;
        self.last_wall = now;

        let sys = Self::system_times();
        let sys_cpu_pct = system_cpu_percent(
            sys.0.saturating_sub(self.last_sys.0),
            sys.1.saturating_sub(self.last_sys.1),
            sys.2.saturating_sub(self.last_sys.2),
        );
        self.last_sys = sys;

        let mut mem = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let _ = unsafe { GlobalMemoryStatusEx(&mut mem) };

        let me = unsafe { GetCurrentProcess() };
        let app_busy = process_busy(me).unwrap_or(0);
        let app_cpu_pct = cpu_percent(app_busy.saturating_sub(self.last_app), wall, self.cores);
        self.last_app = app_busy;
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let _ = unsafe {
            GetProcessMemoryInfo(me, &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb)
        };
        let mut handles = 0u32;
        let _ = unsafe { GetProcessHandleCount(me, &mut handles) };

        let procs = Self::process_times();
        let mut usage = Vec::new();
        let mut dwm_cpu_pct = 0.0;
        for (pid, (name, busy)) in &procs {
            let Some((_, prev)) = self.last_procs.get(pid) else { continue };
            let pct = cpu_percent(busy.saturating_sub(*prev), wall, self.cores);
            if name.eq_ignore_ascii_case("dwm.exe") {
                dwm_cpu_pct += pct;
            }
            usage.push((name.clone(), *pid, pct));
        }
        self.last_procs = procs;

        let (flush_ms_median, flush_ms_max) = median_max(&Self::flush_timings());
        let frame = Self::dwm_frame();
        let dwm_frames = frame.saturating_sub(self.last_dwm_frame);
        self.last_dwm_frame = frame;

        Sample {
            timestamp: chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
            automation_running: crate::automation::is_automation_running(),
            iteration: crate::automation::runner::get_progress().current_iteration,
            sys_cpu_pct,
            mem_load_pct: mem.dwMemoryLoad,
            avail_mb: mem.ullAvailPhys / (1024 * 1024),
            commit_used_mb: (mem.ullTotalPageFile - mem.ullAvailPageFile) / (1024 * 1024),
            commit_limit_mb: mem.ullTotalPageFile / (1024 * 1024),
            app_cpu_pct,
            app_private_mb: pmc.PrivateUsage as u64 / (1024 * 1024),
            app_ws_mb: pmc.WorkingSetSize as u64 / (1024 * 1024),
            app_handles: handles,
            app_gdi: unsafe { GetGuiResources(me, GR_GDIOBJECTS) },
            app_user: unsafe { GetGuiResources(me, GR_USEROBJECTS) },
            dwm_cpu_pct,
            flush_ms_median,
            flush_ms_max,
            dwm_frames,
            top: top_n(usage, 3),
        }
    }
}

/// Appends one line, writing the header first when the file is new or empty.
fn append(path: &Path, line: &str) -> std::io::Result<()> {
    let new = std::fs::metadata(path).map_or(true, |m| m.len() == 0);
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    if new {
        writeln!(f, "{HEADER}")?;
    }
    writeln!(f, "{line}")
}

/// Renames an oversized file to `<name>.1` (replacing the previous generation).
pub fn rotate(path: &Path, max_bytes: u64) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > max_bytes) {
        let old = PathBuf::from(format!("{}.1", path.display()));
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(path, &old);
    }
}

/// Starts the monitor thread (developer mode). Runs until the process exits.
pub fn start(logs_dir: &Path) {
    let path = logs_dir.join(FILE_NAME);
    rotate(&path, MAX_BYTES);
    crate::log(&format!(
        "Developer mode: performance monitor every {} s -> {}",
        INTERVAL.as_secs(),
        crate::paths::relative_display(&path)
    ));
    let spawned = std::thread::Builder::new().name("perf-monitor".into()).spawn(move || {
        let mut sampler = Sampler::new();
        let mut last_warning: Option<Instant> = None;
        loop {
            std::thread::sleep(INTERVAL);
            let s = sampler.sample();
            if let Err(e) = append(&path, &format_line(&s)) {
                crate::log(&format!("PERF: cannot write {}: {e}", path.display()));
            }
            if let Some(w) = stall_warning(&s) {
                if last_warning.map_or(true, |t| t.elapsed() >= Duration::from_secs(60)) {
                    crate::log(&w);
                    last_warning = Some(Instant::now());
                }
            }
        }
    });
    if let Err(e) = spawned {
        crate::log(&format!("PERF: monitor thread failed to start: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_percent_scales_by_cores_and_handles_zero() {
        assert_eq!(cpu_percent(10, 100, 1), 10.0);
        assert_eq!(cpu_percent(280, 100, 28), 10.0);
        assert_eq!(cpu_percent(5, 0, 4), 0.0);
    }

    #[test]
    fn system_cpu_excludes_idle_inside_kernel_time() {
        // kernel 60 (of which idle 50) + user 40 = 100 total, 50 busy
        assert_eq!(system_cpu_percent(50, 60, 40), 50.0);
        assert_eq!(system_cpu_percent(0, 0, 0), 0.0);
    }

    #[test]
    fn median_and_max() {
        assert_eq!(median_max(&[9.0, 120.0, 8.0, 10.0, 7.0]), (9.0, 120.0));
        assert_eq!(median_max(&[]), (0.0, 0.0));
    }

    #[test]
    fn top_n_orders_by_cpu() {
        let u = vec![("a.exe".into(), 1, 1.0), ("b.exe".into(), 2, 5.25), ("c.exe".into(), 3, 3.0), ("d.exe".into(), 4, 0.0)];
        assert_eq!(top_n(u, 3), vec!["b.exe:2:5.2", "c.exe:3:3.0", "a.exe:1:1.0"]);
    }

    #[test]
    fn line_matches_header_columns() {
        let s = Sample { timestamp: "t".into(), top: vec!["x:1:2.0".into()], ..Default::default() };
        let line = format_line(&s);
        assert_eq!(line.split(',').count(), HEADER.split(',').count());
        assert!(line.ends_with(",x:1:2.0,,"));
    }

    #[test]
    fn warning_only_when_flush_stalls() {
        let mut s = Sample { flush_ms_max: 16.0, ..Default::default() };
        assert!(stall_warning(&s).is_none());
        s.flush_ms_max = 250.0;
        assert!(stall_warning(&s).unwrap().contains("DwmFlush max 250 ms"));
    }

    #[test]
    fn rotate_moves_only_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(FILE_NAME);
        std::fs::write(&p, "small").unwrap();
        rotate(&p, 100);
        assert!(p.exists());
        std::fs::write(&p, "x".repeat(200)).unwrap();
        rotate(&p, 100);
        assert!(!p.exists() && dir.path().join(format!("{FILE_NAME}.1")).exists());
    }

    /// Real Win32 sampling works on this machine (ignored: depends on the desktop).
    #[test]
    #[ignore]
    fn live_sample() {
        let mut s = Sampler::new();
        std::thread::sleep(Duration::from_secs(2));
        let x = s.sample();
        eprintln!("{HEADER}\n{}", format_line(&x));
        assert!(x.app_private_mb > 0 && x.commit_limit_mb > 0 && x.app_handles > 0);
    }
}
