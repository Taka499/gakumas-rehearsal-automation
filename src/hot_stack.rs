//! Developer-mode diagnostic: call stacks of the app's busiest thread
//! (`docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md` M3 investigation). During long
//! series an unnamed thread of the app ran at ~96 % of a core while captures
//! slowed down; this records what it executes, so such a slowdown can be traced
//! to a module (graphics driver, capture runtime, an injected third-party DLL,
//! our code…) without a profiler.
//!
//! The thread is sampled in two steps so that the app can neither deadlock nor
//! crash while it is suspended:
//! - [`sample_stack`] suspends it, and while it is suspended makes only two
//!   kernel calls: `GetThreadContext` (its instruction and stack pointers) and
//!   `ReadProcessMemory` of the top of its stack into a buffer allocated
//!   beforehand. Neither takes a user-mode lock the suspended thread could hold
//!   (no heap, loader or function-table lock — an unwinder such as
//!   `RtlLookupFunctionEntry` may), and `ReadProcessMemory` reports a bad
//!   address as an error instead of faulting. Then it resumes the thread.
//! - Afterwards, with the thread running, the copied stack is scanned for values
//!   that point just after a call instruction inside a loaded module — probable
//!   return addresses, innermost first — and each is named `module+0xRVA`.
//!   The scan is heuristic (a stale value left on the stack can appear), which
//!   is acceptable for spotting which module a busy thread lives in.
//!
//! The pure parts — [`looks_like_call_return`], [`csv_safe`] and
//! [`fold_stacks`] — are unit-tested.

use std::collections::HashMap;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HMODULE};
use windows::Win32::System::Diagnostics::Debug::{GetThreadContext, ReadProcessMemory, CONTEXT, CONTEXT_CONTROL_AMD64};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

/// Frames kept per stack (innermost first): the instruction pointer plus up to
/// `MAX_FRAMES - 1` probable return addresses.
pub const MAX_FRAMES: usize = 12;

/// Bytes of stack copied from the stack pointer upwards (halved until a read
/// succeeds when the stack is shallower than this).
const STACK_BYTES: usize = 16 * 1024;

/// `CONTEXT` must be 16-byte aligned for `GetThreadContext`; windows 0.58 does
/// not declare the alignment.
#[repr(C, align(16))]
struct AlignedContext(CONTEXT);

/// Suspends thread `tid` of this process just long enough to read its
/// instruction pointer and the top of its stack, resumes it, then returns the
/// instruction pointer followed by the probable return addresses found on the
/// copied stack (innermost first). `None` if the thread is this one, or cannot
/// be opened, suspended or read.
pub fn sample_stack(tid: u32) -> Option<Vec<u64>> {
    if tid == unsafe { GetCurrentThreadId() } {
        return None;
    }
    let access = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
    let h = unsafe { OpenThread(access, false, tid) }.ok()?;
    let mut stack = vec![0u8; STACK_BYTES]; // allocated before the thread is suspended
    // SAFETY: CONTEXT is plain data; all-zero is a valid initial value.
    let mut ctx = AlignedContext(unsafe { std::mem::zeroed() });
    ctx.0.ContextFlags = CONTEXT_CONTROL_AMD64;
    let mut copied = 0usize;
    let got = unsafe {
        if SuspendThread(h) == u32::MAX {
            false
        } else {
            // Only kernel calls until ResumeThread; none of them can fault or
            // wait on a lock the suspended thread holds.
            let ok = GetThreadContext(h, &mut ctx.0).is_ok();
            if ok {
                let mut len = STACK_BYTES;
                while len >= 512 {
                    let mut read = 0usize;
                    let r = ReadProcessMemory(
                        GetCurrentProcess(),
                        ctx.0.Rsp as *const core::ffi::c_void,
                        stack.as_mut_ptr() as *mut core::ffi::c_void,
                        len,
                        Some(&mut read),
                    );
                    if r.is_ok() || read > 0 {
                        copied = read;
                        break;
                    }
                    len /= 2;
                }
            }
            ResumeThread(h);
            ok
        }
    };
    let _ = unsafe { CloseHandle(h) };
    if !got {
        return None;
    }
    let mut frames = vec![ctx.0.Rip];
    for chunk in stack[..copied - copied % 8].chunks_exact(8) {
        if frames.len() == MAX_FRAMES {
            break;
        }
        let value = u64::from_le_bytes(chunk.try_into().expect("8-byte chunk"));
        if is_return_address(value) {
            frames.push(value);
        }
    }
    Some(frames)
}

/// True when `addr` lies in a loaded module and the bytes just before it
/// encode a call (see [`looks_like_call_return`]).
fn is_return_address(addr: u64) -> bool {
    if addr < 0x10000 || module_of(addr).is_none() {
        return false;
    }
    let mut before = [0u8; 7];
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            (addr - 7) as *const core::ffi::c_void,
            before.as_mut_ptr() as *mut core::ffi::c_void,
            7,
            Some(&mut read),
        )
    };
    ok.is_ok() && read == 7 && looks_like_call_return(&before)
}

/// Whether the 7 bytes before an address end in an x64 `call` instruction, so
/// that the address is where such a call returns to: `E8 rel32`; `FF /2` with
/// a register operand (`FF D0`…), a `[reg+disp8]` operand (`FF 50 38` — a
/// COM/WinRT vtable call), a `[reg+disp32]` operand, or `[rip+disp32]`
/// (`FF 15`, an import-table call); optionally behind a REX prefix.
pub fn looks_like_call_return(before: &[u8; 7]) -> bool {
    let is_call_modrm = |modrm: u8| (modrm >> 3) & 7 == 2;
    // E8 rel32 (5 bytes)
    if before[2] == 0xE8 {
        return true;
    }
    // FF /2 with mod=11 (register): 2 bytes, or 3 with REX
    if before[5] == 0xFF && is_call_modrm(before[6]) && before[6] >> 6 == 3 {
        return true;
    }
    // FF /2 with mod=01 (disp8): 3 bytes (4 with SIB, not distinguished)
    if before[4] == 0xFF && is_call_modrm(before[5]) && before[5] >> 6 == 1 {
        return true;
    }
    // FF /2 with mod=10 (disp32) or mod=00 r/m=101 (rip+disp32): 6 bytes
    if before[1] == 0xFF && is_call_modrm(before[2]) && (before[2] >> 6 == 2 || before[2] & 0xC7 == 0x05) {
        return true;
    }
    false
}

/// The module containing `addr`, if any.
fn module_of(addr: u64) -> Option<HMODULE> {
    // A null address would name the executable itself (GetModuleHandleExW's null case).
    if addr < 0x10000 {
        return None;
    }
    let mut module = HMODULE::default();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    unsafe { GetModuleHandleExW(flags, PCWSTR(addr as *const u16), &mut module) }.ok()?;
    Some(module)
}

/// `module+0xRVA` for an address in this process, or `0x<address>` when it is
/// in no module (generated code or garbage); safe as one CSV field.
pub fn describe(addr: u64) -> String {
    let Some(module) = module_of(addr) else {
        return format!("0x{addr:x}");
    };
    let mut buf = [0u16; 260];
    let len = unsafe { GetModuleFileNameW(module, &mut buf) } as usize;
    let path = String::from_utf16_lossy(&buf[..len]);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    format!("{}+0x{:x}", csv_safe(name), addr - module.0 as u64)
}

/// `text` with the characters that would break a perf-monitor CSV field —
/// commas and line breaks — replaced by `_`. Module and thread names may
/// contain them.
pub fn csv_safe(text: &str) -> String {
    text.chars().map(|c| if matches!(c, ',' | '\n' | '\r') { '_' } else { c }).collect()
}

/// Groups identical stacks (each a list of frame names, innermost first) and
/// returns the `top` most frequent as `count×frame<caller<…`, most frequent
/// first (ties in first-seen order), joined by ` ; `.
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

    #[test]
    fn csv_safe_replaces_separators() {
        assert_eq!(csv_safe("hook,debug.dll"), "hook_debug.dll");
        assert_eq!(csv_safe("a\r\nb"), "a__b");
        assert_eq!(csv_safe("plain.dll"), "plain.dll");
    }

    #[test]
    fn recognises_call_encodings_before_a_return_address() {
        let ends = |tail: &[u8]| {
            let mut b = [0x90u8; 7];
            b[7 - tail.len()..].copy_from_slice(tail);
            looks_like_call_return(&b)
        };
        assert!(ends(&[0xE8, 1, 2, 3, 4]), "call rel32");
        assert!(ends(&[0xFF, 0x15, 1, 2, 3, 4]), "call [rip+disp32]");
        assert!(ends(&[0xFF, 0xD0]), "call rax");
        assert!(ends(&[0x41, 0xFF, 0xD3]), "call r11");
        assert!(ends(&[0xFF, 0x50, 0x38]), "call [rax+0x38] (vtable slot 7)");
        assert!(ends(&[0xFF, 0x90, 1, 2, 3, 4]), "call [rax+disp32]");
        assert!(!ends(&[0x48, 0x89, 0xC3]), "mov rbx, rax");
        assert!(!ends(&[0xFF, 0xE0]), "jmp rax is not a call");
        assert!(!ends(&[0xFF, 0x25, 1, 2, 3, 4]), "jmp [rip+disp32] is not a call");
    }

    /// Samples a busy thread: its instruction pointer lies in this executable,
    /// and the copied stack yields at least one probable return address.
    #[test]
    fn sample_stack_reads_a_busy_thread() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        use std::sync::Arc;
        let stop = Arc::new(AtomicBool::new(false));
        let tid = Arc::new(AtomicU32::new(0));
        let (stop2, tid2) = (stop.clone(), tid.clone());
        let busy = std::thread::spawn(move || {
            tid2.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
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
        let exe = std::env::current_exe().unwrap();
        let exe_name = exe.file_name().unwrap().to_string_lossy().to_string();
        assert!(describe(frames[0]).starts_with(&exe_name), "top frame {}", describe(frames[0]));
        assert!(frames.len() >= 2, "no return addresses found: {:?}", frames.iter().map(|&f| describe(f)).collect::<Vec<_>>());
        assert_eq!(sample_stack(unsafe { GetCurrentThreadId() }), None, "never suspends itself");
    }
}
