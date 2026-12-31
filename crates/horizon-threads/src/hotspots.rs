//! The functions a thread spends its time in, on any player's PC. It needs no symbols: a program's
//! unwind tables say where each function begins, and whoever keeps the build's symbols can name
//! that address later.

use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "hotspots/linux.rs"]
mod os;
#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "hotspots/windows.rs"]
mod os;
#[cfg(not(any(target_os = "linux", all(windows, target_arch = "x86_64"))))]
#[path = "hotspots/other.rs"]
mod os;

const HZ: u32 = 1000;

/// A thread that agreed to be watched.
pub struct Watched(os::Thread);

impl Watched {
    /// The calling thread, which the sampler shall know by `name`; `None` where the system is
    /// one this can't watch.
    pub fn current(name: &'static str) -> Option<Self> {
        os::Thread::current(name).map(Self)
    }

    /// Watches the thread for `time`, from another one.
    pub fn record(&self, time: Duration) -> io::Result<Hotspots> {
        let mut tally = Tally::default();
        self.0
            .sample(HZ, Instant::now() + time, &mut |stack| tally.add(stack))?;
        Ok(tally.finish(&mut os::Modules::new()))
    }
}

/// A function: how much of the time it ran itself, and it or what it called.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// The program or library, and where in it the function begins: `client+0x1a2b0`.
    pub at: String,
    pub own: f64,
    pub total: f64,
}

/// What a recording saw. Shares are between 0 and 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hotspots {
    pub samples: u64,
    pub functions: Vec<Function>,
}

impl Hotspots {
    /// The `limit` functions with the most time of their own, and those with the most in all.
    pub fn top(mut self, limit: usize) -> Self {
        let mut rank = |by: fn(&Function) -> f64| {
            self.functions.sort_by(|a, b| by(b).total_cmp(&by(a)));
            self.functions.get(limit).map_or(0.0, by)
        };
        let total = rank(|f| f.total);
        let own = rank(|f| f.own);
        self.functions.retain(|f| f.own > own || f.total > total);
        self
    }
}

/// Samples by address; stacks are the interrupted address, then return addresses.
#[derive(Default)]
struct Tally {
    samples: u64,
    stacks: HashMap<Vec<usize>, u64>,
}

impl Tally {
    fn add(&mut self, stack: &[usize]) {
        self.samples += 1;
        *self.stacks.entry(stack.to_vec()).or_default() += 1;
    }

    fn finish(self, modules: &mut os::Modules) -> Hotspots {
        let mut names: HashMap<usize, Option<String>> = HashMap::new();
        let mut functions: HashMap<String, [u64; 2]> = HashMap::new();
        for (stack, count) in &self.stacks {
            let mut met: Vec<String> = Vec::with_capacity(stack.len());
            for (depth, &address) in stack.iter().enumerate() {
                // A return address may already belong to the next function.
                let address = address - usize::from(depth > 0 && address > 0);
                let name = names
                    .entry(address)
                    .or_insert_with(|| modules.function(address));
                let Some(name) = name else { continue };
                if depth == 0 {
                    functions.entry(name.clone()).or_default()[0] += count;
                }
                if !met.contains(name) {
                    functions.entry(name.clone()).or_default()[1] += count;
                    met.push(name.clone());
                }
            }
        }
        let share = |count: u64| count as f64 / self.samples.max(1) as f64;
        Hotspots {
            samples: self.samples,
            functions: functions
                .into_iter()
                .map(|(at, [own, total])| Function {
                    at,
                    own: share(own),
                    total: share(total),
                })
                .collect(),
        }
    }
}

/// `C:\games\client.exe` or `/games/client` at `offset`.
#[cfg_attr(
    not(any(target_os = "linux", windows)),
    expect(dead_code, reason = "nothing to name")
)]
fn at(path: &str, offset: usize) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    format!("{name}+{offset:#x}")
}

#[cfg(all(test, any(target_os = "linux", all(windows, target_arch = "x86_64"))))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::mpsc;

    #[inline(never)]
    fn busy(stop: &AtomicBool) -> u64 {
        let mut value = 1u64;
        while !stop.load(Relaxed) {
            for _ in 0..512 {
                value = std::hint::black_box(value.wrapping_mul(6364136223846793005) + 1);
            }
        }
        value
    }

    #[inline(never)]
    fn caller(stop: &AtomicBool) -> u64 {
        std::hint::black_box(busy(stop)).wrapping_add(1)
    }

    /// The main thread of a game keeps megabytes on its stack.
    #[inline(never)]
    fn below_much(stop: &AtomicBool) -> u64 {
        let much = std::hint::black_box([1u8; 3 << 20]);
        caller(stop).wrapping_add(u64::from(much[much.len() / 2]))
    }

    #[test]
    fn a_busy_function_and_its_caller_are_found_without_symbols() {
        found_when("watched", caller);
    }

    #[test]
    fn they_are_found_on_a_full_stack() {
        found_when("watched deep", below_much);
    }

    fn found_when(name: &'static str, runs: fn(&AtomicBool) -> u64) {
        let stop = AtomicBool::new(false);
        let (sender, receiver) = mpsc::channel();
        std::thread::scope(|scope| {
            let watched = || {
                sender.send(Watched::current(name)).unwrap();
                runs(&stop);
            };
            let thread = std::thread::Builder::new().stack_size(8 << 20);
            thread.spawn_scoped(scope, watched).unwrap();
            let watched = receiver
                .recv()
                .unwrap()
                .expect("this system can be watched");
            let seen = watched.record(Duration::from_millis(400));
            stop.store(true, Relaxed);
            let seen = seen.unwrap();
            assert!(seen.samples > 50, "{} samples", seen.samples);
            let mut modules = os::Modules::new();
            let mut share = |f: usize| {
                let at = modules.function(f).expect("every function has unwind data");
                let found = seen.functions.iter().find(|f| f.at == at);
                found.map_or((0.0, 0.0), |f| (f.own, f.total))
            };
            let (own, total) = share(busy as *const () as usize);
            // Its little helpers are functions of their own without optimisation.
            assert!(own > 0.1 && total > 0.7, "busy: {own} of {total}");
            let (own, total) = share(caller as *const () as usize);
            assert!(own < 0.1 && total > 0.7, "caller: {own} of {total}");
        });
    }

    #[test]
    fn top_keeps_what_leads_either_way() {
        let function = |at: &str, own: f64, total: f64| Function {
            at: at.into(),
            own,
            total,
        };
        let seen = Hotspots {
            samples: 10,
            functions: vec![
                function("main", 0.0, 1.0),
                function("leaf", 0.6, 0.6),
                function("rare", 0.1, 0.1),
                function("mid", 0.3, 0.4),
            ],
        };
        let mut kept: Vec<_> = seen.top(1).functions.into_iter().map(|f| f.at).collect();
        kept.sort();
        assert_eq!(kept, ["leaf", "main"]);
    }
}
