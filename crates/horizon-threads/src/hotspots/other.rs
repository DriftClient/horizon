//! Systems without a way to look at another thread's stack here.
use std::io;
use std::time::Instant;

pub enum Thread {}

impl Thread {
    pub fn current(_: &'static str) -> Option<Self> {
        None
    }

    pub fn sample(&self, _: u32, _: Instant, _: &mut dyn FnMut(&[usize])) -> io::Result<()> {
        match *self {}
    }
}

pub struct Modules;

impl Modules {
    pub fn new() -> Self {
        Self
    }

    pub fn function(&mut self, _: usize) -> Option<String> {
        None
    }
}
