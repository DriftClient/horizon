//! Windows x86_64: a dedicated sampler thread pauses each opted-in thread just long enough to
//! copy its registers and top of stack, resumes it, and unwinds the copy off-thread with
//! `RtlVirtualUnwind`. Nothing allocates or locks while the target thread is suspended.

use std::collections::HashMap;
use std::io;
use std::mem::MaybeUninit;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, FILETIME, HANDLE, HMODULE,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, GetThreadContext, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32EnumProcessModules, K32GetModuleBaseNameW, K32GetModuleInformation, MODULEINFO,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetThreadTimes, ResumeThread, SetThreadPriority,
    SuspendThread, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use super::{Config, HDR, MAX_FRAMES, Regs, Ring, TAG_FRAMES, TIME_EVERY, ThreadState, WALL};
use crate::profile::{Sym, Symbols};

/// How much of the stack is copied from its pointer up.
const MAX_STACK: usize = 128 << 10;
/// A stack deeper than this is skipped. Unwinding writes zeros past the copy so a large frame's
/// computed end stays inside the allocation.
const DEEPEST: usize = 64 << 20;
/// `CONTEXT_CONTROL | CONTEXT_INTEGER | CONTEXT_FLOATING_POINT` of `CONTEXT_AMD64`.
const REGISTERS: u32 = 0x10_000B;

#[repr(C, align(16))]
struct Registers(CONTEXT);

pub struct Target {
    handle: HANDLE,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            handle: std::ptr::null_mut(),
        }
    }
}

// SAFETY: a thread handle belongs to the process, not the thread that duplicated it.
unsafe impl Send for Target {}
// SAFETY: Win32 thread query/suspend/resume calls may be issued from any thread.
unsafe impl Sync for Target {}

impl Drop for Target {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: this Target owns the duplicated handle and closes it once.
            unsafe { CloseHandle(self.handle) };
        }
    }
}

impl Target {
    pub fn current() -> Option<Self> {
        let mut handle: HANDLE = std::ptr::null_mut();
        // SAFETY: pseudo-handles are valid for the calling thread/process; `handle` is a live local.
        let ok = unsafe {
            let process = GetCurrentProcess();
            DuplicateHandle(
                process,
                GetCurrentThread(),
                process,
                &mut handle,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        (ok != 0 && !handle.is_null()).then_some(Self { handle })
    }
}

fn filetime_ns(ft: FILETIME) -> u64 {
    (((ft.dwHighDateTime as u64) << 32) | u64::from(ft.dwLowDateTime)).saturating_mul(100)
}

fn handle_cpu_ns(handle: HANDLE) -> u64 {
    if handle.is_null() {
        return 0;
    }
    let (mut create, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: all out-pointers are live locals.
    let ok = unsafe { GetThreadTimes(handle, &mut create, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return 0;
    }
    filetime_ns(kernel).saturating_add(filetime_ns(user))
}

fn handle_cycles(handle: HANDLE) -> Option<u64> {
    if handle.is_null() {
        return None;
    }
    let mut cycles = 0u64;
    // SAFETY: `cycles` is a live local.
    let ok = unsafe { QueryThreadCycleTime(handle, &mut cycles) };
    (ok != 0).then_some(cycles)
}

/// The calling thread's CPU time in nanoseconds.
pub fn thread_cpu_ns() -> u64 {
    // SAFETY: GetCurrentThread returns the valid pseudo-handle for this thread.
    handle_cpu_ns(unsafe { GetCurrentThread() })
}

pub struct Driver {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Driver {
    pub fn stop(&mut self) {
        self.stop.store(true, Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Tracked {
    state: Arc<ThreadState>,
    last_cycles: Option<u64>,
}

/// Spawns the sampler driver thread for `threads`.
pub(super) fn spawn(threads: Vec<Arc<ThreadState>>, config: Config) -> io::Result<Driver> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let period = Duration::from_nanos(1_000_000_000 / u64::from(config.hz.max(1)));
    let tracked: Vec<Tracked> = threads
        .into_iter()
        .map(|state| {
            let last_cycles = handle_cycles(state.target.handle);
            Tracked { state, last_cycles }
        })
        .collect();
    let thread = thread::Builder::new()
        .name("horizon-sampler".into())
        .spawn(move || {
            // SAFETY: elevates only this sampler thread so pacing stays steady.
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            }
            sample_loop(tracked, config.wall, period, &stopped);
        })?;
    Ok(Driver {
        stop,
        thread: Some(thread),
    })
}

fn sample_loop(mut tracked: Vec<Tracked>, wall: bool, period: Duration, stop: &AtomicBool) {
    let mut copy = vec![0usize; (MAX_STACK + DEEPEST) / size_of::<usize>()];
    // SAFETY: zeroed bytes are a valid CONTEXT before setting ContextFlags.
    let mut registers = Registers(unsafe { MaybeUninit::zeroed().assume_init() });
    let mut frames = [0usize; MAX_FRAMES];
    let mut next = Instant::now() + period;

    while !stop.load(Acquire) {
        let now = Instant::now();
        if now < next {
            thread::sleep(next - now);
            if stop.load(Acquire) {
                break;
            }
        }
        next += period;
        let after = Instant::now();
        if after > next + period {
            next = after + period;
        }

        for entry in &mut tracked {
            let state = &entry.state;
            if !state.armed.load(Acquire) {
                continue;
            }
            let handle = state.target.handle;
            if handle.is_null() {
                continue;
            }
            let Some(ring) = state.ring() else {
                continue;
            };
            let cycles = handle_cycles(handle);
            let ran = match (entry.last_cycles, cycles) {
                (Some(prev), Some(curr)) => curr > prev,
                _ => true,
            };
            entry.last_cycles = cycles;
            if !wall && !ran {
                continue;
            }
            let timed = state.seen.fetch_add(1, Relaxed) % TIME_EVERY == 0;
            let started = timed.then(Instant::now);
            if !wall {
                let cpu_ns = handle_cpu_ns(handle);
                if state.cpu_signals.load(Relaxed) == 0 {
                    state.cpu_first_ns.store(cpu_ns, Relaxed);
                }
                state.cpu_last_ns.store(cpu_ns, Relaxed);
                state.cpu_signals.fetch_add(1, Release);
            }
            registers.0.ContextFlags = REGISTERS;
            let captured = copy_thread(handle, state.bounds, &mut registers.0, &mut copy);
            let Some((words, regs)) = captured else {
                ring.dropped.fetch_add(1, Relaxed);
                continue;
            };
            let ctx = state.win_ctx.snapshot();
            let depth = unwind(&mut registers.0, &mut copy[..words], &mut frames);
            let tag = if wall { WALL | u64::from(ran) } else { 0 };
            write_frames(ring, &frames[..depth], ctx, tag, regs);
            state.samples.fetch_add(1, Relaxed);
            if let Some(started) = started {
                state
                    .timed_ns
                    .fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
                state.timed.fetch_add(1, Relaxed);
            }
        }
    }
}

fn copy_thread(
    handle: HANDLE,
    bounds: crate::unwind::StackBounds,
    registers: &mut CONTEXT,
    copy: &mut [usize],
) -> Option<(usize, Regs)> {
    // SAFETY: handle allows suspend/resume/get-context; target is resumed on every path and
    // nothing between SuspendThread and ResumeThread allocates or takes a lock.
    unsafe {
        if SuspendThread(handle) == u32::MAX {
            return None;
        }
        let mut out = None;
        if GetThreadContext(handle, registers) != 0 {
            let from = registers.Rsp as usize;
            let regs = Regs {
                pc: registers.Rip as usize,
                fp: registers.Rbp as usize,
                sp: from,
                lr: 0,
            };
            if from.is_multiple_of(size_of::<usize>())
                && from >= bounds.lo
                && from < bounds.hi
                && bounds.hi - from <= DEEPEST
            {
                let most = MAX_STACK / size_of::<usize>();
                let words = ((bounds.hi - from) / size_of::<usize>()).min(most);
                if words > 0 {
                    std::ptr::copy_nonoverlapping(from as *const usize, copy.as_mut_ptr(), words);
                    out = Some((words, regs));
                }
            }
        }
        ResumeThread(handle);
        out
    }
}

fn write_frames(ring: &Ring, frames: &[usize], ctx: super::Context, value: u64, regs: Regs) {
    let payload = frames.len() * size_of::<usize>();
    if let Some(slot) = ring.reserve(payload) {
        if !frames.is_empty() {
            // SAFETY: reserve gave `HDR + payload` bytes in an 8-aligned slot.
            unsafe {
                let dst = slot.payload().cast::<usize>();
                std::ptr::copy_nonoverlapping(frames.as_ptr(), dst, frames.len());
            }
        }
        slot.write_with_ctx(TAG_FRAMES, payload, value, regs, ctx);
        ring.publish(&slot);
    }
}

/// Walks the copied stack using Windows x64 unwind tables after the target thread has resumed.
fn unwind(registers: &mut CONTEXT, stack: &mut [usize], out: &mut [usize; MAX_FRAMES]) -> usize {
    let start = registers.Rsp as usize;
    let real = start..start + size_of_val(stack);
    let copied = stack.as_ptr() as usize;
    let end = copied + size_of_val(stack);
    let moved = |value: usize| {
        if real.contains(&value) {
            value - real.start + copied
        } else {
            value
        }
    };
    for word in stack.iter_mut() {
        *word = moved(*word);
    }
    for register in [
        &mut registers.Rsp,
        &mut registers.Rbp,
        &mut registers.Rbx,
        &mut registers.Rsi,
        &mut registers.Rdi,
        &mut registers.R12,
        &mut registers.R13,
        &mut registers.R14,
        &mut registers.R15,
    ] {
        *register = moved(*register as usize) as u64;
    }
    let mut depth = 0;
    while depth < out.len() && registers.Rip != 0 {
        out[depth] = registers.Rip as usize;
        depth += 1;
        let at = registers.Rsp as usize;
        if at < copied || at + size_of::<usize>() > end {
            break;
        }
        // SAFETY: `at` lies inside `stack`, stack pointers were redirected into the copy, and
        // `RtlLookupFunctionEntry` / `RtlVirtualUnwind` read unwind metadata for loaded modules.
        unsafe {
            let mut base = 0;
            let within = registers.Rip.saturating_sub(u64::from(depth > 1));
            let entry = RtlLookupFunctionEntry(within, &mut base, std::ptr::null_mut());
            if entry.is_null() {
                if depth > 1 {
                    break;
                }
                registers.Rip = *(at as *const u64);
                registers.Rsp += size_of::<usize>() as u64;
                continue;
            }
            let (mut data, mut frame) = (std::ptr::null_mut(), 0);
            RtlVirtualUnwind(
                UNW_FLAG_NHANDLER,
                base,
                registers.Rip,
                entry,
                registers,
                &mut data,
                &mut frame,
                std::ptr::null_mut(),
            );
        }
        if registers.Rsp as usize <= at {
            break;
        }
    }
    depth
}

struct ModuleRange {
    name: String,
    base: u64,
    end: u64,
}

fn loaded_modules() -> Vec<ModuleRange> {
    // SAFETY: queries only the current process's loaded module list.
    unsafe {
        let process = GetCurrentProcess();
        let mut handles: Vec<HMODULE> = vec![std::ptr::null_mut(); 128];
        let mut needed = 0u32;
        loop {
            let bytes = (handles.len() * size_of::<HMODULE>()) as u32;
            if K32EnumProcessModules(process, handles.as_mut_ptr(), bytes, &mut needed) == 0 {
                return Vec::new();
            }
            let count = needed as usize / size_of::<HMODULE>();
            if count <= handles.len() {
                handles.truncate(count);
                break;
            }
            handles.resize(count, std::ptr::null_mut());
        }
        let mut modules = Vec::with_capacity(handles.len());
        let mut name_buf = [0u16; 260];
        for module in handles {
            let mut info = MODULEINFO::default();
            if K32GetModuleInformation(
                process,
                module,
                &mut info,
                size_of::<MODULEINFO>() as u32,
            ) == 0
            {
                continue;
            }
            let len = K32GetModuleBaseNameW(
                process,
                module,
                name_buf.as_mut_ptr(),
                name_buf.len() as u32,
            );
            let name = if len > 0 {
                String::from_utf16_lossy(&name_buf[..len as usize])
            } else {
                "unknown".into()
            };
            let base = info.lpBaseOfDll as u64;
            let end = base.saturating_add(u64::from(info.SizeOfImage));
            modules.push(ModuleRange { name, base, end });
        }
        modules
    }
}

fn fallback_module(addr: u64) -> Option<(String, u64)> {
    let mut base = 0u64;
    let mut name_buf = [0u16; 260];
    // SAFETY: reads unwind metadata for `addr` and the base name of the owning module if found.
    unsafe {
        let entry = RtlLookupFunctionEntry(addr, &mut base, std::ptr::null_mut());
        if entry.is_null() || base == 0 {
            return None;
        }
        let len = K32GetModuleBaseNameW(
            GetCurrentProcess(),
            base as HMODULE,
            name_buf.as_mut_ptr(),
            name_buf.len() as u32,
        );
        let name = if len > 0 {
            String::from_utf16_lossy(&name_buf[..len as usize])
        } else {
            "unknown".into()
        };
        Some((name, addr.wrapping_sub(base)))
    }
}

/// Maps sample addresses to module-relative offsets (`[client.exe 0x<rva>]`) so offline
/// symbol tables (`symbols.gz`) can name every frame without shipping PDBs.
pub(crate) fn symbolize(addrs: impl IntoIterator<Item = u64>) -> Symbols {
    let modules = loaded_modules();
    let mut frames = HashMap::new();
    let mut offsets = HashMap::new();
    for addr in addrs {
        if let Some(m) = modules.iter().find(|m| addr >= m.base && addr < m.end) {
            let svma = addr - m.base;
            frames.insert(
                addr,
                vec![Sym {
                    name: format!("[{} 0x{svma:x}]", m.name),
                    file: None,
                    line: 0,
                }],
            );
            offsets.insert(addr, svma);
        } else if let Some((name, svma)) = fallback_module(addr) {
            frames.insert(
                addr,
                vec![Sym {
                    name: format!("[{name} 0x{svma:x}]"),
                    file: None,
                    line: 0,
                }],
            );
            offsets.insert(addr, svma);
        } else {
            frames.insert(
                addr,
                vec![Sym {
                    name: format!("[unmapped 0x{addr:x}]"),
                    file: None,
                    line: 0,
                }],
            );
        }
    }
    Symbols::from_maps(frames, offsets)
}

pub(super) fn tick_ring_bytes(samples: usize) -> usize {
    samples.max(2) * super::align8(HDR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[inline(never)]
    fn spin_known(ms: u64) {
        let start = Instant::now();
        let mut x = 1u64;
        while start.elapsed() < Duration::from_millis(ms) {
            for _ in 0..10_000 {
                x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
            }
        }
        std::hint::black_box(x);
    }

    #[test]
    fn windows_sampler_captures_and_resolves_frames() {
        assert!(super::super::sampled_thread("win-sampler-test"));
        super::super::set_tick(77);
        super::super::set_span(42);
        let session = super::super::start(
            Config {
                hz: 200,
                ring_samples: 64,
                unwind: super::super::Unwind::Auto,
                stack_copy_kib: 16,
                wall: true,
            },
            |name| name == "win-sampler-test",
        )
        .expect("windows sampler should start");
        spin_known(120);
        super::super::tick_end(12_345_678);
        let mut seen = Vec::new();
        let mut saw_ctx = false;
        let mut saw_tick = false;
        let stats = session.stop(|name, rec| {
            if name == "win-sampler-test" {
                if rec.kind == super::super::Kind::Tick {
                    saw_tick = rec.value == 12_345_678 && rec.ctx.tick == 77;
                } else if rec.depth > 0 {
                    if rec.ctx.tick == 77 && rec.ctx.span == 42 {
                        saw_ctx = true;
                    }
                    seen.extend_from_slice(rec.stack());
                }
            }
        });
        assert!(stats.samples > 0, "expected samples, got {:?}", stats);
        assert!(!seen.is_empty(), "expected unwound frames");
        assert!(saw_ctx, "expected tick/span context on sampled frames");
        assert!(saw_tick, "expected tick_end marker from tick_ring");
        let syms = symbolize(seen.iter().take(4).map(|&a| a as u64));
        for &addr in seen.iter().take(4) {
            let frames = syms.frames(addr as u64);
            assert!(!frames.is_empty(), "missing frame entry for 0x{addr:x}");
            assert!(
                frames[0].name.starts_with('[') && frames[0].name.contains("0x"),
                "unexpected frame name: {:?}",
                frames[0]
            );
        }
        // Print one resolved sample so Wine output shows module+offset directly.
        let first = seen[0] as u64;
        eprintln!(
            "resolved[0] = {} (offset=0x{:x}, samples={})",
            syms.frames(first)[0].name,
            syms.module_offset(first),
            stats.samples
        );
    }
}
