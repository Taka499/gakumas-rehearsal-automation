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
//! bytes, working set, handles, GDI/USER objects; DWM's CPU (read through the
//! `\Process(dwm)\% Processor Time` performance counter, because the app cannot
//! open `dwm.exe` for its process times even when elevated); how long
//! `DwmFlush` blocks (it returns at the compositor's next present, so a starved
//! compositor shows up as a long flush); the three processes using the most CPU
//! (among those the app can open); the app's three busiest threads by name
//! (percent of one core; the GUI runs on `main`); how many window captures ran,
//! their average duration and its split by phase (setup, session, frame, copy,
//! close); and whether automation is running.
//! When the flush stalls, a `PERF:` warning also goes to the active log (the
//! session log during a run), at most once a minute.
//!
//! Sampling is plain Win32/PDH calls (no PowerShell) and costs a few
//! milliseconds per interval. The formatting and arithmetic are pure functions,
//! unit-tested; the Win32 reads live in [`Sampler`].

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, LocalFree, FILETIME, HANDLE, HLOCAL};
use windows::core::w;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE,
    PDH_FMT_DOUBLE,
};

/// pdh.h `PDH_FMT_NOCAP100` (not exported by windows 0.58): do not cap a
/// process counter at 100 % of one processor.
const PDH_FMT_NOCAP100: PDH_FMT = PDH_FMT(0x0000_8000);
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, Thread32First, Thread32Next, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetActiveProcessorCount, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetGuiResources,
    GetProcessHandleCount, GetProcessTimes, GetSystemTimes, GetThreadDescription, GetThreadTimes, OpenProcess,
    OpenThread, ALL_PROCESSOR_GROUPS, GR_GDIOBJECTS, GR_USEROBJECTS, PROCESS_QUERY_LIMITED_INFORMATION,
    THREAD_QUERY_LIMITED_INFORMATION,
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
/// A thread of the app busier than this (percent of one core) has its call
/// stack sampled ([`crate::hot_stack`]); the M3 investigation's busy thread ran
/// at ~96 %.
const HOT_THREAD_PCT: f64 = 50.0;
/// Stack samples per perf sample, and the gap between them.
const STACK_SAMPLES: usize = 20;
const STACK_GAP: Duration = Duration::from_millis(10);

/// The CSV header (one line per sample).
pub const HEADER: &str = "timestamp,automation_running,iteration,sys_cpu_pct,mem_load_pct,avail_mb,commit_used_mb,commit_limit_mb,\
app_cpu_pct,app_private_mb,app_ws_mb,app_handles,app_gdi,app_user,dwm_cpu_pct,\
dwm_flush_ms_median,dwm_flush_ms_max,top1,top2,top3,app_threads,captures,capture_ms_avg,cap_setup_ms,cap_session_ms,cap_frame_ms,cap_copy_ms,cap_close_ms,hot_stacks";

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
    /// `name:pid:cpu%` of the busiest processes, most first.
    pub top: Vec<String>,
    /// The app's busiest threads, `name:tid:pct` (percent of ONE core), joined by `|`.
    pub app_threads: String,
    /// Window captures since the previous sample, and their mean duration (ms).
    pub captures: u64,
    pub capture_ms_avg: f64,
    /// Mean milliseconds per capture for each phase: setup, session, frame, copy, close.
    pub capture_phase_ms: [f64; 5],
    /// When an app thread ran above [`HOT_THREAD_PCT`]: `name:tid:pct` then its
    /// most frequent call stacks (`count×frame<caller<…`, see
    /// [`crate::hot_stack::fold_stacks`]); empty otherwise.
    pub hot_stacks: String,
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

/// The busiest threads as `name:tid:pct` joined by `|` (pct = percent of one core).
pub fn format_threads(mut usage: Vec<(String, u32, f64)>, n: usize) -> String {
    usage.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    usage.into_iter().take(n).map(|(name, tid, pct)| format!("{name}:{tid}:{pct:.1}")).collect::<Vec<_>>().join("|")
}

/// One CSV line (no newline). Process names contain no commas on Windows.
pub fn format_line(s: &Sample) -> String {
    let top = |i: usize| s.top.get(i).cloned().unwrap_or_default();
    format!(
        "{},{},{},{:.1},{},{},{},{},{:.1},{},{},{},{},{},{:.1},{:.1},{:.1},{},{},{},{},{},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{}",
        s.timestamp, s.automation_running as u8, s.iteration, s.sys_cpu_pct, s.mem_load_pct, s.avail_mb,
        s.commit_used_mb, s.commit_limit_mb, s.app_cpu_pct, s.app_private_mb, s.app_ws_mb, s.app_handles,
        s.app_gdi, s.app_user, s.dwm_cpu_pct, s.flush_ms_median, s.flush_ms_max,
        top(0), top(1), top(2), s.app_threads, s.captures, s.capture_ms_avg,
        s.capture_phase_ms[0], s.capture_phase_ms[1], s.capture_phase_ms[2], s.capture_phase_ms[3], s.capture_phase_ms[4], s.hot_stacks,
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

/// DWM's CPU through PDH (`\Process(dwm)\% Processor Time`, percent of one logical
/// processor). PDH needs two collections for a rate; the first is taken at
/// construction. None when the counter is unavailable.
struct DwmCpu {
    query: isize,
    counter: isize,
}

impl DwmCpu {
    fn new() -> Option<Self> {
        let (mut query, mut counter) = (0isize, 0isize);
        unsafe {
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(query, w!("\\Process(dwm)\\% Processor Time"), 0, &mut counter) != 0 {
                return None;
            }
            let _ = PdhCollectQueryData(query);
        }
        Some(Self { query, counter })
    }

    /// Percent of one logical processor since the previous read.
    fn read(&self) -> Option<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100.0);
            if PdhGetFormattedCounterValue(self.counter, fmt, None, &mut value) != 0 {
                return None;
            }
            Some(value.Anonymous.doubleValue)
        }
    }
}

/// Holds the previous readings the deltas are computed from.
pub struct Sampler {
    cores: u32,
    last_wall: Instant,
    last_sys: (u64, u64, u64),
    last_app: u64,
    /// pid → (exe name, busy time) from the previous sample.
    last_procs: HashMap<u32, (String, u64)>,
    dwm_cpu: Option<DwmCpu>,
    /// tid → (name, busy time) of this process's threads at the previous sample.
    last_threads: HashMap<u32, (String, u64)>,
    /// The thread that started the monitor (the GUI/main thread), labelled `main`.
    main_tid: u32,
}

impl Sampler {
    pub fn new() -> Self {
        let mut s = Self {
            cores: unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1),
            last_wall: Instant::now(),
            last_sys: (0, 0, 0),
            last_app: 0,
            last_procs: HashMap::new(),
            dwm_cpu: DwmCpu::new(),
            last_threads: HashMap::new(),
            main_tid: 0,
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

    /// Busy time and name of every thread of this process. Unnamed threads
    /// are `main` (the monitor's starting thread) or `unnamed`.
    fn thread_times(main_tid: u32) -> HashMap<u32, (String, u64)> {
        let mut out = HashMap::new();
        let me = unsafe { GetCurrentProcessId() };
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
            return out;
        };
        let mut entry = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = unsafe { Thread32First(snap, &mut entry) }.is_ok();
        while ok {
            if entry.th32OwnerProcessID == me {
                let tid = entry.th32ThreadID;
                if let Ok(h) = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) } {
                    let (mut c, mut e, mut k, mut u) =
                        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
                    if unsafe { GetThreadTimes(h, &mut c, &mut e, &mut k, &mut u) }.is_ok() {
                        let mut name = String::new();
                        if let Ok(p) = unsafe { GetThreadDescription(h) } {
                            name = unsafe { p.to_string() }.unwrap_or_default();
                            let _ = unsafe { LocalFree(HLOCAL(p.0 as *mut core::ffi::c_void)) };
                        }
                        if name.is_empty() {
                            name = if tid == main_tid { "main".into() } else { "unnamed".into() };
                        }
                        out.insert(tid, (name, ft(k) + ft(u)));
                    }
                    let _ = unsafe { CloseHandle(h) };
                }
            }
            ok = unsafe { Thread32Next(snap, &mut entry) }.is_ok();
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
        for (pid, (name, busy)) in &procs {
            let Some((_, prev)) = self.last_procs.get(pid) else { continue };
            usage.push((name.clone(), *pid, cpu_percent(busy.saturating_sub(*prev), wall, self.cores)));
        }
        self.last_procs = procs;
        // PDH reports percent of ONE logical processor; convert to machine share
        // like every other CPU column.
        let dwm_cpu_pct = self.dwm_cpu.as_ref().and_then(DwmCpu::read).map_or(0.0, |p| p / self.cores as f64);

        let (flush_ms_median, flush_ms_max) = median_max(&Self::flush_timings());

        let threads = Self::thread_times(self.main_tid);
        let thread_usage: Vec<(String, u32, f64)> = threads
            .iter()
            .filter_map(|(tid, (name, busy))| {
                let (_, prev) = self.last_threads.get(tid)?;
                Some((name.clone(), *tid, cpu_percent(busy.saturating_sub(*prev), wall, 1)))
            })
            .collect();
        self.last_threads = threads;
        let hot_stacks = Self::hot_stacks(&thread_usage);
        let cap = crate::capture::screenshot::take_capture_stats();
        let per_capture_ms = |micros: u64| if cap.count == 0 { 0.0 } else { micros as f64 / cap.count as f64 / 1000.0 };
        let captures = cap.count;
        let capture_ms_avg = per_capture_ms(cap.total_micros);
        let capture_phase_ms = cap.phase_micros.map(per_capture_ms);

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
            top: top_n(usage, 3),
            app_threads: format_threads(thread_usage, 3),
            captures,
            capture_ms_avg,
            capture_phase_ms,
            hot_stacks,
        }
    }

    /// Call stacks of the busiest app thread (not this monitor's own) when it
    /// ran above [`HOT_THREAD_PCT`] over the last interval.
    fn hot_stacks(usage: &[(String, u32, f64)]) -> String {
        let me = unsafe { GetCurrentThreadId() };
        let Some((name, tid, pct)) = usage
            .iter()
            .filter(|(_, tid, pct)| *tid != me && *pct >= HOT_THREAD_PCT)
            .max_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
        else {
            return String::new();
        };
        let mut stacks = Vec::new();
        for _ in 0..STACK_SAMPLES {
            if let Some(frames) = crate::hot_stack::sample_stack(*tid) {
                stacks.push(
                    frames.iter().take_while(|&&f| f != 0).map(|&f| crate::hot_stack::describe(f)).collect::<Vec<_>>(),
                );
            }
            std::thread::sleep(STACK_GAP);
        }
        format!("{}:{tid}:{pct:.1} {}", crate::hot_stack::csv_safe(name), crate::hot_stack::fold_stacks(&stacks, 3))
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

/// Renames the file to `<name>.1` (replacing the previous generation) when it
/// is oversized or was written with a different header (older column set), so
/// rows of two layouts never share a file.
pub fn rotate(path: &Path, max_bytes: u64) {
    let oversized = std::fs::metadata(path).is_ok_and(|m| m.len() > max_bytes);
    let other_layout = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.lines().next().map(|h| h != HEADER))
        .unwrap_or(false);
    if oversized || other_layout {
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
    let main_tid = unsafe { GetCurrentThreadId() };
    let spawned = std::thread::Builder::new().name("perf-monitor".into()).spawn(move || {
        let mut sampler = Sampler::new();
        sampler.main_tid = main_tid;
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
    fn threads_sorted_and_joined() {
        let u = vec![("main".into(), 1, 20.0), ("automation".into(), 2, 85.25), ("ocr-worker".into(), 3, 0.5), ("x".into(), 4, 0.0)];
        assert_eq!(format_threads(u, 3), "automation:2:85.2|main:1:20.0|ocr-worker:3:0.5");
        assert_eq!(format_threads(vec![], 3), "");
    }

    #[test]
    fn line_matches_header_columns() {
        let s = Sample { timestamp: "t".into(), top: vec!["x:1:2.0".into()], ..Default::default() };
        let line = format_line(&s);
        assert_eq!(line.split(',').count(), HEADER.split(',').count());
        assert!(line.ends_with(",x:1:2.0,,,,0,0.0,0.0,0.0,0.0,0.0,0.0,"));
        let hot = Sample { hot_stacks: "unnamed:7:96.0 3×a.dll+0x10<b.dll+0x20 ; 1×c.dll+0x30".into(), ..s };
        let line = format_line(&hot);
        assert_eq!(line.split(',').count(), HEADER.split(',').count());
        assert!(line.ends_with(",unnamed:7:96.0 3×a.dll+0x10<b.dll+0x20 ; 1×c.dll+0x30"));
    }

    #[test]
    fn warning_only_when_flush_stalls() {
        let mut s = Sample { flush_ms_max: 16.0, ..Default::default() };
        assert!(stall_warning(&s).is_none());
        s.flush_ms_max = 250.0;
        assert!(stall_warning(&s).unwrap().contains("DwmFlush max 250 ms"));
    }

    #[test]
    fn rotate_moves_oversized_or_other_layout_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(FILE_NAME);
        std::fs::write(&p, format!("{HEADER}\nrow\n")).unwrap();
        rotate(&p, 1000);
        assert!(p.exists(), "small current-layout file must stay");
        std::fs::write(&p, "old,header\nrow\n").unwrap();
        rotate(&p, 1000);
        assert!(!p.exists(), "older layout must be set aside");
        std::fs::write(&p, format!("{HEADER}\n{}", "x".repeat(200))).unwrap();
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
        assert!(x.dwm_cpu_pct > 0.0, "DWM CPU should be readable through PDH");
        assert!(!x.app_threads.is_empty(), "own threads should be listed");
    }
}
