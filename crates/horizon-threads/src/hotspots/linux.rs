//! Linux: the sampler's signals, with `.eh_frame` telling where functions begin.
use crate::eh::{Loaded, loaded_modules};
use crate::sampler::{self, Kind};
use addr2line::gimli::{
    BaseAddresses, EhFrame, EhFrameHdr, EndianSlice, NativeEndian, UnwindSection,
};
use object::{Object, ObjectSection};
use std::fs::File;
use std::io;
use std::time::{Duration, Instant};

const DRAIN_EVERY: Duration = Duration::from_millis(100);

pub struct Thread(&'static str);

impl Thread {
    pub fn current(name: &'static str) -> Option<Self> {
        // The sampler knows a thread by its first name for good.
        let name = sampler::sampled_name().unwrap_or(name);
        sampler::sampled_thread(name).then_some(Self(name))
    }

    pub fn sample(
        &self,
        hz: u32,
        until: Instant,
        each: &mut dyn FnMut(&[usize]),
    ) -> io::Result<()> {
        let config = sampler::Config {
            hz,
            ..sampler::Config::default()
        };
        let mut session = sampler::start(config, |name| name == self.0)?;
        let mut take = |_: &str, record: &sampler::Record| {
            if record.kind == Kind::Cpu && record.depth > 0 {
                each(record.stack());
            }
        };
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(DRAIN_EVERY));
            session.drain(&mut take);
        }
        session.stop(take);
        Ok(())
    }
}

struct Module {
    loaded: Loaded,
    /// `None` until something in it is asked for.
    tables: Option<Tables>,
}

#[derive(Default)]
struct Tables {
    bases: BaseAddresses,
    frame: Vec<u8>,
    header: Vec<u8>,
}

impl Tables {
    fn read(path: &str) -> Option<Self> {
        let file = File::open(path).ok()?;
        // SAFETY: the mapping is read-only and dropped here; a game doesn't change its own files.
        let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
        let object = object::File::parse(&*map).ok()?;
        let section = |name: &str| {
            let section = object.section_by_name(name)?;
            Some((section.address(), section.data().ok()?.to_vec()))
        };
        let (frame_at, frame) = section(".eh_frame")?;
        let (header_at, header) = section(".eh_frame_hdr")?;
        let bases = BaseAddresses::default()
            .set_eh_frame(frame_at)
            .set_eh_frame_hdr(header_at);
        Some(Self {
            bases,
            frame,
            header,
        })
    }

    fn begin(&self, address: u64) -> Option<u64> {
        let frame = EhFrame::new(&self.frame, NativeEndian);
        let header = EhFrameHdr::new(&self.header, NativeEndian)
            .parse(&self.bases, size_of::<usize>() as u8)
            .ok()?;
        let entry = header
            .table()?
            .fde_for_address(
                &frame,
                &self.bases,
                address,
                EhFrame::<EndianSlice<NativeEndian>>::cie_from_offset,
            )
            .ok()?;
        Some(entry.initial_address())
    }
}

pub struct Modules(Vec<Module>);

impl Modules {
    pub fn new() -> Self {
        let module = |loaded| Module {
            loaded,
            tables: None,
        };
        Self(loaded_modules().into_iter().map(module).collect())
    }

    /// Where the function at `address` begins; the address itself where nothing tells.
    pub fn function(&mut self, address: usize) -> Option<String> {
        let address = address as u64;
        let module = self
            .0
            .iter_mut()
            .find(|m| m.loaded.range.contains(&address))?;
        let path = module.loaded.path.as_str();
        let tables = module
            .tables
            .get_or_insert_with(|| Tables::read(path).unwrap_or_default());
        let offset = address - module.loaded.base;
        let begin = tables.begin(offset).unwrap_or(offset);
        let own = path == "/proc/self/exe";
        let program = own.then(std::env::current_exe).and_then(Result::ok);
        let name = program.map(|p| p.to_string_lossy().into_owned());
        Some(super::at(
            name.as_deref().unwrap_or(path),
            usize::try_from(begin).ok()?,
        ))
    }
}
