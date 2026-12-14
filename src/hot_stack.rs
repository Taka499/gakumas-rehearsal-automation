//! Developer-mode diagnostic: call stacks of the app's busiest thread
//! (`docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md` M3 investigation). During long
//! series an unnamed thread of the app runs at ~96 % of a core while captures
//! slow down; this records what it executes, so the slowdown can be traced to a
//! module (graphics driver, capture runtime, our code…) without a profiler.
//!
//! [`sample_stack`] suspends the thread for a few microseconds, walks its stack
//! with the x64 unwind tables, and resumes it. Nothing is allocated, locked or
//! logged while the thread is suspended (it might hold the heap lock); module
//! names are looked up only afterwards. `RtlLookupFunctionEntry` takes the
//! loader's function-table lock in shared mode, so a thread suspended while
//! loading a DLL could stall the walk — accepted for a developer-mode tool.
//! [`fold_stacks`] is the pure part: it groups identical stacks for the CSV.

use std::collections::HashMap;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HMODULE};
use windows::Win32::System::Diagnostics::Debug::{
    GetThreadContext, RtlLookupFunctionEntry, RtlVirtualUnwind, CONTEXT, CONTEXT_FULL_AMD64, UNW_FLAG_NHANDLER,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Threading::{
    OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// Frames kept per stack (innermost first).
pub const MAX_FRAMES: usize = 12;

/// `CONTEXT` must be 16-byte aligned for `GetThreadContext`; windows 0.58 does
/// not declare the alignment.
#[repr(C, align(16))]
struct AlignedContext(CONTEXT);

/// Return addresses of one stack, innermost first; unused slots are 0.
pub type Frames = [u64; MAX_FRAMES];

/// Suspends thread `tid` of this process, walks its stack and resumes it.
/// `None` if the thread cannot be opened, suspended or read.
pub fn sample_stack(tid: u32) -> Option<Frames> {
    let access = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
    let h = unsafe { OpenThread(access, false, tid) }.ok()?;
    let mut frames: Frames = [0; MAX_FRAMES];
    // SAFETY: CONTEXT is plain data; all-zero is a valid initial value.
    let mut ctx = AlignedContext(unsafe { std::mem::zeroed() });
    ctx.0.ContextFlags = CONTEXT_FULL_AMD64;
    let ok = unsafe {
        if SuspendThread(h) == u32::MAX {
            false
        } else {
            let got = GetThreadContext(h, &mut ctx.0).is_ok();
            if got {
                walk(&mut ctx.0, &mut frames);
            }
            ResumeThread(h);
            got
        }
    };
    let _ = unsafe { CloseHandle(h) };
    ok.then_some(frames)
}

/// Unwinds `ctx` in place, recording each frame's instruction pointer. Stops
/// at the first frame without unwind data (other than a leaf at the top), so
/// it never reads stack memory the unwind tables do not describe.
///
/// SAFETY: `ctx` must be the context of a suspended thread of this process.
unsafe fn walk(ctx: &mut CONTEXT, frames: &mut Frames) {
    for (i, slot) in frames.iter_mut().enumerate() {
        let pc = ctx.Rip;
        if pc == 0 {
            break;
        }
        *slot = pc;
        let mut image_base = 0u64;
        let entry = unsafe { RtlLookupFunctionEntry(pc, &mut image_base, None) };
        if entry.is_null() {
            if i != 0 {
                break;
            }
            // A leaf function at the top: its return address is at [rsp].
            ctx.Rip = unsafe { *(ctx.Rsp as *const u64) };
            ctx.Rsp += 8;
        } else {
            let mut handler_data = std::ptr::null_mut();
            let mut establisher = 0u64;
            unsafe {
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, image_base, pc, entry, ctx, &mut handler_data, &mut establisher, None)
            };
        }
    }
}

/// `module+0xRVA` for an address in this process, or `0x<address>` when it is
/// in no module (JIT or garbage).
pub fn describe(addr: u64) -> String {
    let mut module = HMODULE::default();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if unsafe { GetModuleHandleExW(flags, PCWSTR(addr as *const u16), &mut module) }.is_err() {
        return format!("0x{addr:x}");
    }
    let mut buf = [0u16; 260];
    let len = unsafe { GetModuleFileNameW(module, &mut buf) } as usize;
    let path = String::from_utf16_lossy(&buf[..len]);
    let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
    format!("{}+0x{:x}", name, addr - module.0 as u64)
}

/// Groups identical stacks (each a list of frame names, innermost first) and
/// returns the `top` most frequent as `count×frame<caller<…`, most frequent
/// first (ties in first-seen order), joined by ` ; `. Frames contain no commas,
/// so the result is one CSV field.
pub fn fold_stacks(stacks: &[Vec<String>], top: usize) -> String {
    let mut counts: HashMap<&[String], (usize, usize)> = HashMap::new();
    for (i, s) in stacks.iter().enumerate() {
        counts.entry(s.as_slice()).or_insert((0, i)).0 += 1;
    }
    let mut groups: Vec<(&[String], (usize, usize))> = counts.into_iter().collect();
    groups.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.1 .1.cmp(&b.1 .1)));
    groups
        .into_iter()
        .take(top)
        .map(|(frames, (n, _))| format!("{n}×{}", frames.join("<")))
        .collect::<Vec<_>>()
        .join(" ; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(frames: &[&str]) -> Vec<String> {
        frames.iter().map(|f| f.to_string()).collect()
    }

    #[test]
    fn fold_counts_identical_stacks_most_frequent_first() {
        let stacks = vec![s(&["c"]), s(&["a", "b"]), s(&["a", "b"]), s(&["c"]), s(&["a", "b"])];
        assert_eq!(fold_stacks(&stacks, 5), "3×a<b ; 2×c");
    }

    #[test]
    fn fold_keeps_first_seen_order_on_ties_and_limits_to_top() {
        let stacks = vec![s(&["x"]), s(&["y"]), s(&["z"])];
        assert_eq!(fold_stacks(&stacks, 2), "1×x ; 1×y");
    }

    #[test]
    fn fold_of_nothing_is_empty() {
        assert_eq!(fold_stacks(&[], 3), "");
    }

    /// Walks this test's own stack from another thread: the innermost frames
    /// must lie in this executable and the walk must reach several frames.
    #[test]
    fn sample_stack_walks_a_busy_thread() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        use std::sync::Arc;
        let stop = Arc::new(AtomicBool::new(false));
        let tid = Arc::new(AtomicU32::new(0));
        let (stop2, tid2) = (stop.clone(), tid.clone());
        let busy = std::thread::spawn(move || {
            tid2.store(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }, Ordering::SeqCst);
            let mut x = 0u64;
            while !stop2.load(Ordering::Relaxed) {
                x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
            }
            x
        });
        while tid.load(Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        let frames = sample_stack(tid.load(Ordering::SeqCst)).expect("sampled");
        stop.store(true, Ordering::Relaxed);
        busy.join().unwrap();
        let depth = frames.iter().take_while(|&&f| f != 0).count();
        let exe = std::env::current_exe().unwrap();
        let exe_name = exe.file_name().unwrap().to_string_lossy().to_string();
        assert!(describe(frames[0]).starts_with(&exe_name), "top frame {}", describe(frames[0]));
        assert!(depth >= 3, "only {depth} frames");
    }
}
