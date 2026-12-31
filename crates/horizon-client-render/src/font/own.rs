//! The game's own letters as pictures, for text an executable draws in a typeface that lacks them.
use super::{
    BitmapGlyph, Cache, DEFAULT, Font, Glyph, Provider, Rect, ensure_unihex, hex_glyph, hex_pixels,
    resource_path,
};
use horizon_hooks::letters::{Letter, Own};

/// No letter is larger.
const SIDE: u32 = 256;

impl Font {
    /// The default font's picture of `c`, unless it has none.
    pub fn own_letter(&self, c: char) -> Option<Own> {
        let mut cache = self.cache.borrow_mut();
        let Cache {
            sets,
            strips,
            unihex,
            own_sheet,
            ..
        } = &mut *cache;
        let (_, set) = sets.iter_mut().find(|(id, _)| id == DEFAULT)?;
        for provider in &mut set.providers {
            let (glyph, picture) = match provider {
                Provider::Space(filter, advances) if filter.passes(self.uniform, self.japanese) => {
                    let Some(&advance) = advances.get(&c) else {
                        continue;
                    };
                    let glyph = Glyph {
                        advance,
                        ..Glyph::default()
                    };
                    (glyph, None)
                }
                Provider::Bitmap(filter, glyphs) if filter.passes(self.uniform, self.japanese) => {
                    match glyphs.get(&c) {
                        Some(BitmapGlyph::Sheet(cell)) if cell.w <= SIDE && cell.h <= SIDE => {
                            let pixels = cell.pixels(strips)?;
                            (cell.glyph, Some((cell.w, cell.h, pixels)))
                        }
                        Some(BitmapGlyph::Sheet(_)) => return None,
                        Some(BitmapGlyph::Atlas(glyph)) => match glyph.rect {
                            Some(cell) => (*glyph, Some(self.stitched(cell, own_sheet)?)),
                            None => (*glyph, None),
                        },
                        None => continue,
                    }
                }
                Provider::Unihex(filter, lazy, loaded)
                    if filter.passes(self.uniform, self.japanese) =>
                {
                    let table = ensure_unihex(&self.source, lazy, loaded, unihex);
                    let Some(hex) = table.get(u32::from(c)) else {
                        continue;
                    };
                    let wide = (hex.right.saturating_sub(hex.left) + 1).min(32);
                    let pixels = hex_pixels(&hex, wide);
                    (hex_glyph(&hex, wide), Some((wide, 16, pixels)))
                }
                Provider::TrueType(filter, face) if filter.passes(self.uniform, self.japanese) => {
                    let Some(id) = face.glyph_id(c) else { continue };
                    face.glyph(id, (SIDE, SIDE), false)?
                }
                _ => continue,
            };
            return Some(own(glyph, picture));
        }
        None
    }

    /// The pixels of a letter whose sheet is in the atlas, from the sheet's file: the atlas is on
    /// the graphics card. `last` keeps the sheet for the next letter.
    fn stitched(&self, cell: Rect, last: &mut Option<Sheet>) -> Option<(u32, u32, Vec<u8>)> {
        if cell.w > SIDE || cell.h > SIDE {
            return None;
        }
        let (u, v) = ((cell.u0 + cell.u1) / 2.0, (cell.v0 + cell.v1) / 2.0);
        let holds =
            |sheet: &Rect| (sheet.u0..sheet.u1).contains(&u) && (sheet.v0..sheet.v1).contains(&v);
        let (name, sheet) = self.sheets.iter().find(|(_, sheet)| holds(sheet))?;
        if last.as_ref().is_none_or(|last| last.name != *name) {
            let path = resource_path(&format!("{name}.png"), "textures", "");
            let file = self.source.read(&path).ok()?;
            let (width, _, pixels) = crate::hud::decode_bytes(&file).ok()?;
            *last = Some(Sheet {
                name: name.clone(),
                width,
                pixels,
            });
        }
        let Sheet { width, pixels, .. } = last.as_ref()?;
        let x = ((cell.u0 - sheet.u0) * self.atlas.0 as f32).round() as usize;
        let y = ((cell.v0 - sheet.v0) * self.atlas.1 as f32).round() as usize;
        let mut rgba = Vec::new();
        for row in y..y + cell.h as usize {
            let start = (row * *width as usize + x) * 4;
            rgba.extend_from_slice(pixels.get(start..start + cell.w as usize * 4)?);
        }
        Some((cell.w, cell.h, rgba))
    }
}

/// A sheet of letters read again from its file.
pub(super) struct Sheet {
    name: String,
    width: u32,
    pixels: Vec<u8>,
}

fn own(glyph: Glyph, picture: Option<(u32, u32, Vec<u8>)>) -> Own {
    let (width, height, pixels) = picture.unwrap_or_default();
    let dense = (height as f32 / (glyph.bottom - glyph.top)).clamp(0.01, 64.0);
    // Also turns what is no number into 1.
    let dense = if height == 0 || dense.is_nan() {
        1.0
    } else {
        dense
    };
    Own {
        letter: Letter {
            advance: glyph.advance,
            left: (glyph.left * dense).round() as i32,
            // The game's letters stand 7 pixels below the top of their line.
            up: ((7.0 - glyph.top) * dense).round() as i32,
            width,
            height,
            cover: pixels.chunks_exact(4).map(|rgba| rgba[3]).collect(),
        },
        dense,
    }
}
