//! HUD parts whose finished geometry is kept until what they show changes.
use super::{Blend, HudBatch, HudVertex};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

#[derive(Default)]
pub struct Kept {
    key: Option<u64>,
    vertices: Vec<HudVertex>,
    blends: Vec<(Range<u32>, Blend)>,
}

impl Kept {
    /// Draw what was kept under `key`, or `draw` anew and keep that. `key` must tell apart all
    /// that `draw` depends on besides the batch's size; `draw` answers whether its result may be
    /// kept at all.
    pub fn draw(
        &mut self,
        batch: &mut HudBatch,
        key: impl Hash,
        draw: impl FnOnce(&mut HudBatch) -> bool,
    ) {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        [batch.width, batch.height, batch.scale]
            .map(f32::to_bits)
            .hash(&mut hasher);
        let key = hasher.finish();
        let start = batch.vertices.len() as u32;
        if self.key == Some(key) {
            batch.vertices.extend_from_slice(&self.vertices);
            for (range, blend) in &self.blends {
                batch.blend_range(range.start + start..range.end + start, *blend);
            }
            return;
        }
        let others = |batch: &HudBatch| {
            [
                batch.text_blocks.len(),
                batch.pictures.len(),
                batch.inline_profiles.len(),
                batch.dynamic_commands.len(),
            ]
        };
        let before = others(batch);
        let lasting = draw(batch);
        self.key = None;
        self.vertices.clear();
        self.blends.clear();
        let vertices = batch.vertices.get(start as usize..).unwrap_or_default();
        // Only plain quads: whatever else a frame needs has to be asked for in every frame.
        if !lasting
            || others(batch) != before
            || vertices.iter().any(|v| v.text > super::NATIVE_HUD_TEXT)
        {
            return;
        }
        for (range, blend) in batch.blends.iter().rev() {
            if range.end <= start {
                break;
            }
            if !matches!(blend, Blend::GuiFill(..) | Blend::Alpha) {
                self.blends.clear();
                return;
            }
            let from = range.start.max(start) - start;
            self.blends.push((from..range.end - start, *blend));
        }
        self.blends.reverse();
        self.vertices.extend_from_slice(vertices);
        self.key = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::GuiFill;

    fn quad(batch: &mut HudBatch, x: f32) {
        let mut vertex: HudVertex = bytemuck::Zeroable::zeroed();
        vertex.pos = [x, 0.0];
        batch.vertices.extend([vertex; 6]);
    }

    fn frame(kept: &mut Kept, key: u32, lasting: bool, drawn: &mut u32) -> HudBatch {
        let mut batch = HudBatch::scratch([1280, 720]);
        let start = batch.vertices.len();
        quad(&mut batch, 1.0);
        batch.blend_since(start, Blend::GuiFill(GuiFill::Alpha, None));
        kept.draw(&mut batch, key, |batch| {
            *drawn += 1;
            let start = batch.vertices.len();
            quad(batch, key as f32);
            batch.blend_since(start, Blend::GuiFill(GuiFill::Alpha, None));
            quad(batch, 9.0);
            lasting
        });
        batch
    }

    #[test]
    fn a_kept_part_draws_the_same_until_its_key_changes() {
        let (mut kept, mut drawn) = (Kept::default(), 0);
        let fresh = frame(&mut kept, 2, true, &mut drawn);
        let again = frame(&mut kept, 2, true, &mut drawn);
        assert_eq!(drawn, 1);
        let bytes = |batch: &HudBatch| bytemuck::cast_slice::<_, u8>(&batch.vertices).to_vec();
        assert_eq!(bytes(&fresh), bytes(&again));
        assert_eq!(fresh.runs(), again.runs());
        frame(&mut kept, 3, true, &mut drawn);
        assert_eq!(drawn, 2);
        frame(&mut kept, 4, false, &mut drawn);
        frame(&mut kept, 4, false, &mut drawn);
        assert_eq!(drawn, 4, "a part that moves by itself is never kept");
    }
}
