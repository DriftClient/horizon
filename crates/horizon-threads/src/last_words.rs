//! What a game says when Windows ends it for a memory fault or the like, which no panic hook
//! sees: the fault, where it was and how the thread got there, on standard error. Programs need no
//! symbols: whoever keeps the build's can name the addresses later, as for [`crate::hotspots`].
use std::fmt::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, HMODULE, LocalFree};
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_POINTERS, EXCEPTION_RECORD, RtlLookupFunctionEntry, RtlVirtualUnwind,
    SetUnhandledExceptionFilter, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::ProcessStatus::K32GetModuleBaseNameW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetCurrentThreadId, GetCurrentThreadStackLimits,
    GetThreadDescription,
};

const MAX_FRAMES: usize = 64;
/// `EXCEPTION_CONTINUE_SEARCH`: Windows goes on to end the game, with the same exit code.
const GO_ON: i32 = 0;

/// Call it once, early. Faults somebody handles are not reported.
pub fn install() {
    // SAFETY: `report` has the signature Windows asks for and lives as long as the program.
    unsafe { SetUnhandledExceptionFilter(Some(report)) };
}

/// A line without the heap, which the fault may have broken or left locked. What is too long is
/// cut off.
struct Line {
    bytes: [u8; 256],
    length: usize,
}

impl Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // The last byte is kept for the line's end.
        let room = self.bytes.len() - 1 - self.length;
        let text = &text.as_bytes()[..text.len().min(room)];
        self.bytes[self.length..][..text.len()].copy_from_slice(text);
        self.length += text.len();
        Ok(())
    }
}

/// Writes at once, so that a fault in what follows loses nothing.
fn say(text: fmt::Arguments) {
    let mut line = Line {
        bytes: [0; 256],
        length: 0,
    };
    let _ = line.write_fmt(text);
    line.bytes[line.length] = b'\n';
    let mut written = 0;
    // SAFETY: the buffer is a live local of at least that length.
    unsafe {
        WriteFile(
            GetStdHandle(STD_ERROR_HANDLE),
            line.bytes.as_ptr(),
            line.length as u32 + 1,
            &mut written,
            std::ptr::null_mut(),
        );
    }
}

/// UTF-16 from Windows.
struct Wide<'a>(&'a [u16]);

impl fmt::Display for Wide<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        char::decode_utf16(self.0.iter().copied())
            .try_for_each(|c| f.write_char(c.unwrap_or(char::REPLACEMENT_CHARACTER)))
    }
}

unsafe extern "system" fn report(fault: *const EXCEPTION_POINTERS) -> i32 {
    static SAID: AtomicBool = AtomicBool::new(false);
    // Another thread may fail too, and so may this function.
    if SAID.swap(true, Ordering::Relaxed) {
        return GO_ON;
    }
    // SAFETY: Windows passes the fault's record and registers, valid during this call.
    unsafe {
        let EXCEPTION_POINTERS {
            ExceptionRecord: record,
            ContextRecord: registers,
        } = *fault;
        what(&*record);
        stack(*registers);
        thread();
    }
    GO_ON
}

fn what(record: &EXCEPTION_RECORD) {
    let code = record.ExceptionCode as u32;
    if record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION && record.NumberParameters >= 2 {
        let how = match record.ExceptionInformation[0] {
            0 => "reading",
            1 => "writing",
            _ => "running",
        };
        let at = record.ExceptionInformation[1];
        say(format_args!(
            "Horizon: the game crashed, {code:#x} {how} {at:#x}"
        ));
    } else {
        say(format_args!("Horizon: the game crashed, {code:#x}"));
    }
}

/// Says each function on the thread's stack, the innermost first.
///
/// # Safety
/// The registers are the calling thread's, from further down its stack.
unsafe fn stack(mut registers: CONTEXT) {
    let (mut low, mut top) = (0, 0);
    // SAFETY: the out-pointers are live locals.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut top) };
    for depth in 0..MAX_FRAMES {
        let at = registers.Rsp as usize;
        if at < low || at + size_of::<usize>() > top || !at.is_multiple_of(size_of::<usize>()) {
            return;
        }
        // SAFETY: the stack pointer is inside this thread's stack (checked above); the tables come
        // from Windows for the address asked about.
        unsafe {
            // The return address may already belong to the next function.
            let within = registers.Rip.wrapping_sub(u64::from(depth > 0));
            let mut base = 0;
            let entry = RtlLookupFunctionEntry(within, &mut base, std::ptr::null_mut());
            if entry.is_null() {
                say(format_args!("  {within:#x} in no known program"));
                // Only a function that calls nothing has no entry, or a call that led nowhere: the
                // caller is on top.
                if depth > 0 {
                    return;
                }
                registers.Rip = *(at as *const u64);
                registers.Rsp += size_of::<usize>() as u64;
                continue;
            }
            let mut name = [0u16; 64];
            // Reads the list of modules without its lock.
            let length = K32GetModuleBaseNameW(
                GetCurrentProcess(),
                base as HMODULE,
                name.as_mut_ptr(),
                name.len() as u32,
            );
            let name = Wide(&name[..(length as usize).min(name.len())]);
            say(format_args!("  {name}+{:#x}", within - base));
            let (mut data, mut frame) = (std::ptr::null_mut(), 0);
            RtlVirtualUnwind(
                UNW_FLAG_NHANDLER,
                base,
                registers.Rip,
                entry,
                &mut registers,
                &mut data,
                &mut frame,
                std::ptr::null_mut(),
            );
        }
        if registers.Rip == 0 || registers.Rsp as usize <= at {
            return;
        }
    }
}

/// Last, as Windows takes the name's memory from the heap.
fn thread() {
    let mut name = std::ptr::null_mut();
    // SAFETY: Windows gives a string that ends with a zero, which is freed once.
    unsafe {
        let id = GetCurrentThreadId();
        if GetThreadDescription(GetCurrentThread(), &mut name) < 0 || name.is_null() {
            say(format_args!("  on thread {id}"));
            return;
        }
        let length = (0..64).take_while(|i| *name.add(*i) != 0).count();
        let words = Wide(std::slice::from_raw_parts(name, length));
        say(format_args!("  on thread {id} {words}"));
        LocalFree(name.cast());
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    const FAILS: &str = "HORIZON_TEST_LAST_WORDS";

    #[inline(never)]
    fn read(from: usize) -> u8 {
        // SAFETY: none, this is the fault the test is about, in a process of its own.
        unsafe { std::ptr::read_volatile(from as *const u8) }
    }

    #[test]
    fn a_memory_fault_says_where_it_was() {
        if std::env::var_os(FAILS).is_some() {
            super::install();
            let fails = std::thread::Builder::new().name("fails".into());
            let _ = fails
                .spawn(|| read(std::hint::black_box(0x10)))
                .unwrap()
                .join();
            return;
        }
        let this = std::env::current_exe().unwrap();
        let ended = Command::new(&this)
            .args(["a_memory_fault_says_where_it_was", "--nocapture"])
            .env(FAILS, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ended.stderr);
        assert_eq!(ended.status.code(), Some(0xc000_0005_u32 as i32), "{said}");
        assert!(
            said.contains("the game crashed, 0xc0000005 reading 0x10\n"),
            "{said}"
        );
        let program = this.file_name().unwrap().to_string_lossy();
        assert!(
            said.matches(&format!("  {program}+0x")).count() > 2,
            "{said}"
        );
        assert!(said.trim_end().ends_with(" fails"), "{said}");
    }
}
