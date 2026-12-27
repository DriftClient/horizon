//! Windows: the thread is stopped for as long as copying its registers and stack takes, and the
//! copy is unwound while it runs on. Nothing here may allocate or lock while it is stopped: it
//! could hold that very lock.
use std::io;
use std::mem::MaybeUninit;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HMODULE,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, GetThreadContext, IMAGE_RUNTIME_FUNCTION_ENTRY, RtlLookupFunctionEntry,
    RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::ProcessStatus::K32GetModuleBaseNameW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetCurrentThreadStackLimits, ResumeThread, SuspendThread,
};

const MAX_FRAMES: usize = 64;
/// How much of the stack is looked at, from its pointer on. The main thread keeps more than a
/// megabyte in use, most of it below all that ever runs.
const MAX_STACK: usize = 128 << 10;
/// A stack in use above this is not looked at. Only what is touched of it takes memory.
const DEEPEST: usize = 64 << 20;
/// `CONTEXT_CONTROL | CONTEXT_INTEGER | CONTEXT_FLOATING_POINT` of `CONTEXT_AMD64`.
const REGISTERS: u32 = 0x10_000B;

/// The registers, which Windows wants on a 16 byte boundary.
#[repr(C, align(16))]
struct Registers(CONTEXT);

pub struct Thread {
    handle: HANDLE,
    /// One past the last byte of its stack.
    top: usize,
}

// SAFETY: a thread handle is the process's, not the thread's that opened it.
unsafe impl Send for Thread {}
// SAFETY: see Send; the calls made with it may come from any thread.
unsafe impl Sync for Thread {}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own and closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

impl Thread {
    pub fn current(_: &'static str) -> Option<Self> {
        let (mut handle, mut low, mut top) = (std::ptr::null_mut(), 0, 0);
        // SAFETY: the out-pointers are live locals, and the pseudo handles are always valid here.
        let done = unsafe {
            GetCurrentThreadStackLimits(&mut low, &mut top);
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
        (done != 0).then_some(Self { handle, top })
    }

    pub fn sample(
        &self,
        hz: u32,
        until: Instant,
        each: &mut dyn FnMut(&[usize]),
    ) -> io::Result<()> {
        let every = Duration::from_secs(1) / hz.max(1);
        // The unwinder reads where a frame ends, which for a large one is past what was copied.
        // No frame is larger than its stack, so with room for a whole one behind the copy it
        // finds zeros there, and stops.
        let mut copy = vec![0usize; (MAX_STACK + DEEPEST) / size_of::<usize>()];
        // SAFETY: all-zero is a valid CONTEXT.
        let mut registers = Registers(unsafe { MaybeUninit::zeroed().assume_init() });
        let mut frames = [0usize; MAX_FRAMES];
        while Instant::now() < until {
            std::thread::sleep(every);
            registers.0.ContextFlags = REGISTERS;
            if let Some(words) = self.copy(&mut registers.0, &mut copy)? {
                let depth = unwind(&mut registers.0, &mut copy[..words], &mut frames);
                each(&frames[..depth]);
            }
        }
        Ok(())
    }

    /// Copies the registers and the stack in use, and says how many words that was.
    fn copy(&self, registers: &mut CONTEXT, copy: &mut [usize]) -> io::Result<Option<usize>> {
        // SAFETY: the handle allows both calls; the thread is resumed on every way out, and until
        // then nothing below allocates or locks.
        unsafe {
            if SuspendThread(self.handle) == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            let mut words = None;
            // Also waits until the thread has really stopped.
            if GetThreadContext(self.handle, registers) != 0 {
                let from = registers.Rsp as usize;
                if from.is_multiple_of(size_of::<usize>())
                    && from < self.top
                    && self.top - from <= DEEPEST
                {
                    let most = MAX_STACK / size_of::<usize>();
                    let size = ((self.top - from) / size_of::<usize>()).min(most);
                    // The stack from its pointer to its top is mapped, and nobody writes it now.
                    std::ptr::copy_nonoverlapping(from as *const usize, copy.as_mut_ptr(), size);
                    words = Some(size);
                }
            }
            ResumeThread(self.handle);
            Ok(words)
        }
    }
}

/// Walks the copied stack. What points into the real one is turned to point into the copy first,
/// as the unwinder follows such pointers.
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
        // SAFETY: the stack pointer is inside the copy (checked above), whose pointers lead into
        // it; the tables come from Windows for the address asked about.
        unsafe {
            let mut base = 0;
            // The return address may already belong to the next function.
            let within = registers.Rip - u64::from(depth > 1);
            let entry = RtlLookupFunctionEntry(within, &mut base, std::ptr::null_mut());
            if entry.is_null() {
                // Only a function that calls nothing has no entry: its caller is on top.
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

pub struct Modules;

impl Modules {
    pub fn new() -> Self {
        Self
    }

    /// Where the function at `address` begins; `None` outside every program and library.
    pub fn function(&mut self, address: usize) -> Option<String> {
        let mut base = 0;
        let mut name = [0u16; 260];
        // SAFETY: a found entry stays valid while its module is loaded, and the name's length is
        // passed with it.
        unsafe {
            let entry: *const IMAGE_RUNTIME_FUNCTION_ENTRY =
                RtlLookupFunctionEntry(address as u64, &mut base, std::ptr::null_mut());
            let begin = entry.as_ref()?.BeginAddress as usize;
            let length = K32GetModuleBaseNameW(
                GetCurrentProcess(),
                base as HMODULE,
                name.as_mut_ptr(),
                name.len() as u32,
            );
            let name = String::from_utf16_lossy(&name[..length as usize]);
            Some(super::at(&name, begin))
        }
    }
}
