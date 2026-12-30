//! One picture that several surfaces of the code above the engine draw from. The renderer keeps
//! one copy, and only what changed in it is sent to the graphics card.

/// `area` (left, top, width and height in pixels) was filled when the picture got `version`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub version: u64,
    pub area: [u32; 4],
}

/// The picture as it is now.
#[derive(Clone, Copy, Debug)]
pub struct Sheet<'a> {
    /// Another picture has another one, also after the code that draws it was loaded anew.
    pub id: u64,
    /// Grows with every change.
    pub version: u64,
    pub width: u32,
    pub height: u32,
    /// All of it, RGBA.
    pub rgba: &'a [u8],
    /// What was filled since it was begun, the oldest first. A filled part never changes again.
    pub changes: &'a [Change],
}
