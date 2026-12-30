//! The GUI atlas's animated sprites, frame by frame (vanilla's or a Polytone `mode`'s).
use super::Rect;
use crate::sprites::{FrameBlend, SpriteAnimation};

/// A sprite of the atlas that moves, and the frames it needs at the atlas's size.
pub struct Animated {
    rect: Rect,
    animation: SpriteAnimation,
    shown: Option<FrameBlend>,
    /// The frame at hand and the next one, when the atlas holds them at another size: a sprite
    /// blending from one to the other needs both on every tick.
    fitted: [Option<(usize, Vec<u8>)>; 2],
}

impl Animated {
    pub fn new(rect: Rect, animation: SpriteAnimation) -> Self {
        Self {
            rect,
            animation,
            shown: None,
            fitted: [None, None],
        }
    }

    /// Whether it shows a frame already that only a tick changes.
    pub fn shows_until_next_tick(&self) -> bool {
        self.animation.mode().is_none() && self.shown.is_some()
    }

    /// The pixels of `blend` at `w` x `h`, mixed in `mixed` where two frames show at once.
    fn pixels<'a>(
        &'a mut self,
        blend: FrameBlend,
        (w, h): (u32, u32),
        mixed: &'a mut Vec<u8>,
    ) -> &'a [u8] {
        let Self {
            animation, fitted, ..
        } = self;
        if !animation.fits(w, h) {
            // What was next is usually what shows now.
            if fitted[1].as_ref().is_some_and(|(at, _)| *at == blend.frame) {
                fitted.swap(0, 1);
            }
            let wanted = [Some(blend.frame), (blend.millis > 0).then_some(blend.next)];
            for (slot, frame) in fitted.iter_mut().zip(wanted) {
                if let Some(frame) = frame
                    && slot.as_ref().is_none_or(|(at, _)| *at != frame)
                {
                    *slot = Some((frame, animation.resized_pixels(frame, w, h)));
                }
            }
        }
        let frame = |slot: usize, frame: usize| match &fitted[slot] {
            Some((at, pixels)) if *at == frame => pixels.as_slice(),
            _ => animation.pixels(frame),
        };
        let current = frame(0, blend.frame);
        if blend.millis == 0 {
            return current;
        }
        mix(current, frame(1, blend.next), blend.millis, mixed);
        mixed
    }
}

/// `current` mixed `millis` thousandths of the way towards `next`.
fn mix(current: &[u8], next: &[u8], millis: u32, out: &mut Vec<u8>) {
    out.clear();
    out.resize(current.len().min(next.len()), 0);
    let rest = 1000 - millis;
    for ((out, &a), &b) in out.iter_mut().zip(current).zip(next) {
        *out = ((u32::from(a) * rest + u32::from(b) * millis + 500) / 1000) as u8;
    }
}

impl super::HudRenderer {
    /// Shows each animated sprite's frame: its mcmeta's, or what its Polytone `mode` picks.
    pub(crate) fn animate(
        &mut self,
        uploads: &mut crate::gfx::upload::Uploads,
        encoder: &mut wgpu::CommandEncoder,
        tick: u64,
        animator: &crate::gfx::animate::SpriteAnimator,
    ) {
        let inputs = animator.mode_inputs();
        let inputs = Some(&inputs);
        let Some(texture) = &self.atlas_texture else {
            return;
        };
        let mut mixed = std::mem::take(&mut self.mixed_frame);
        for sprite in &mut self.sprite_animations {
            // `SpriteContents.AnimationState`: the frame from the mcmeta's
            // list, blended into the next one by the sub-frame's thousandths
            // when the sprite interpolates; or what a Polytone `mode` picks.
            let blend = sprite.animation.blend_with(tick, inputs);
            if sprite.shown == Some(blend) {
                continue;
            }
            let rect = sprite.rect;
            let (w, h) = rect.texels((texture.width(), texture.height()));
            let pixels = sprite.pixels(blend, (w, h), &mut mixed);
            uploads.texture(
                encoder,
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: (rect.u0 * texture.width() as f32).round() as u32,
                        y: (rect.v0 * texture.height() as f32).round() as u32,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                w,
                h,
                pixels,
            );
            sprite.shown = Some(blend);
        }
        self.mixed_frame = mixed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_frames_blend_as_freshly_resized_ones_do() {
        let frames: Vec<Vec<u8>> = (0..4u8)
            .map(|f| {
                (0..8 * 8 * 4)
                    .map(|i| (i as u8).wrapping_mul(f + 3))
                    .collect()
            })
            .collect();
        let animation = crate::sprites::test_frames(0, frames, "{}");
        let rect = Rect {
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
            w: 8,
            h: 8,
        };
        let mut mixed = Vec::new();
        for size in [8, 16, 4] {
            let mut sprite = Animated::new(rect, animation.clone());
            // On, on again, a jump back and a jump ahead.
            for (frame, next) in [(0, 1), (1, 2), (2, 3), (0, 1), (3, 0), (1, 3)] {
                for millis in [0, 1, 250, 999] {
                    let next = if millis == 0 { frame } else { next };
                    let blend = FrameBlend {
                        frame,
                        next,
                        millis,
                    };
                    let current = animation.resized_pixels(frame, size, size);
                    let other = animation.resized_pixels(next, size, size);
                    let expected: Vec<u8> = current
                        .iter()
                        .zip(&other)
                        .map(|(&a, &b)| {
                            let sum = u32::from(a) * (1000 - millis) + u32::from(b) * millis;
                            ((sum + 500) / 1000) as u8
                        })
                        .collect();
                    assert_eq!(sprite.pixels(blend, (size, size), &mut mixed), expected);
                }
            }
        }
    }
}
