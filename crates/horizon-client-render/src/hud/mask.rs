//! Soft masks over a part of the HUD ([`Mask`]).
use super::{HudBatch, batch::clip_quad};
use horizon_hooks::screens::Mask;

impl HudBatch {
    /// Cut what was drawn since `start` off at the mask's sides and fade it out towards them.
    pub fn mask_since(&mut self, start: usize, mask: &Mask) {
        let [x, y, w, h] = mask.area;
        self.clip_since(start, x, y, x + w, y + h);
        self.soften_since(start, mask);
    }

    /// Only the fading of [`Self::mask_since`], for what lies wholly inside: anything that
    /// reaches out of the mask stays as it is.
    pub fn soften_since(&mut self, start: usize, mask: &Mask) {
        let [x, y, w, h] = mask.area;
        let soft = mask.soft.map(|side| side.max(0.0));
        if start >= self.vertices.len() || soft == [0.0; 4] {
            return;
        }
        let first = self.split_run(start as u32);
        // Quads are cut where a side begins to fade; between the cuts it changes evenly.
        let cuts = |from: f32, to: f32, near: f32, far: f32| {
            let (a, b) = (from + near, to - far);
            [f32::NEG_INFINITY, a.min(b), a.max(b), f32::INFINITY]
        };
        let columns = cuts(x, x + w, soft[0], soft[2]);
        let rows = cuts(y, y + h, soft[1], soft[3]);
        let side = |far: f32, soft: f32| {
            if soft > 0.0 {
                (far / soft).clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        const SLACK: f32 = 0.1;
        let old = self.vertices.split_off(start);
        let mut moved = Vec::with_capacity(old.len() / 6 + 1);
        for q in old.as_chunks::<6>().0 {
            moved.push(self.vertices.len() as u32);
            let inside = q.iter().all(|v| {
                (x - SLACK..=x + w + SLACK).contains(&v.pos[0])
                    && (y - SLACK..=y + h + SLACK).contains(&v.pos[1])
            });
            if !inside {
                self.vertices.extend_from_slice(q);
                continue;
            }
            let from = self.vertices.len();
            for row in rows.windows(2) {
                for column in columns.windows(2) {
                    if row[0] < row[1] && column[0] < column[1] {
                        let part = [column[0], row[0], column[1], row[1]];
                        clip_quad(*q, part, &mut self.vertices);
                    }
                }
            }
            for v in &mut self.vertices[from..] {
                let [px, py] = v.pos;
                let strong = side(px - x, soft[0])
                    * side(py - y, soft[1])
                    * side(x + w - px, soft[2])
                    * side(y + h - py, soft[3]);
                let alpha = ((v.color >> 24) as f32 * strong).round() as u32;
                v.color = v.color & 0x00FF_FFFF | alpha << 24;
            }
        }
        moved.push(self.vertices.len() as u32);
        let at = |v: u32| moved[((v as usize).saturating_sub(start) / 6).min(moved.len() - 1)];
        for (range, _) in &mut self.blends[first..] {
            if range.start as usize >= start {
                *range = at(range.start)..at(range.end);
            }
        }
        self.blends.retain(|(range, _)| !range.is_empty());
    }
}
