use std::time::Instant;

const MAX_SAMPLES: usize = 1 << 20;

/// One sample per mouse batch, from the oldest accepted device callback.
/// The frame return is CPU-side: a threaded renderer may only have queued it.
#[derive(Default)]
pub(super) struct MouseLatency {
    oldest: Option<Instant>,
    turned: Option<Instant>,
    pub(super) turn_ms: Vec<f32>,
    pub(super) frame_ms: Vec<f32>,
    pub(super) discarded: usize,
    pub(super) undrawn: usize,
}

fn elapsed_ms(start: Instant, end: Instant) -> f32 {
    end.saturating_duration_since(start).as_secs_f32() * 1000.0
}

impl MouseLatency {
    pub(super) fn event(&mut self, at: Instant) {
        self.oldest.get_or_insert(at);
    }

    pub(super) fn turn(&mut self, at: Instant, moved: bool) {
        // Never carry a turn across redraws: a failed draw is not a measured frame.
        if self.turned.take().is_some() {
            self.undrawn += 1;
        }
        if let Some(first) = self.oldest.take() {
            if moved {
                if self.turn_ms.len() < MAX_SAMPLES {
                    self.turn_ms.push(elapsed_ms(first, at));
                }
                self.turned = Some(first);
            } else {
                self.discarded += 1;
            }
        }
    }

    pub(super) fn frame_return(&mut self, at: Instant, drawn: bool) {
        if let Some(first) = self.turned.take() {
            if drawn {
                if self.frame_ms.len() < MAX_SAMPLES {
                    self.frame_ms.push(elapsed_ms(first, at));
                }
            } else {
                self.undrawn += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn oldest_callback_is_sampled_once_at_turn_and_frame_return() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut latency = MouseLatency::default();
        latency.event(at(1));
        latency.event(at(3));
        latency.turn(at(5), true);
        latency.frame_return(at(8), true);
        latency.turn(at(9), true);
        latency.frame_return(at(10), true);
        assert_eq!(latency.turn_ms, [4.0]);
        assert_eq!(latency.frame_ms, [7.0]);
    }

    #[test]
    fn discarded_and_undrawn_batches_are_not_counted_as_rendered_input() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut latency = MouseLatency::default();
        latency.event(at(1));
        latency.turn(at(2), false);
        latency.frame_return(at(3), true);
        latency.event(at(4));
        latency.turn(at(5), true);
        latency.frame_return(at(6), false);
        latency.frame_return(at(7), true);
        assert_eq!(latency.turn_ms, [1.0]);
        assert!(latency.frame_ms.is_empty());
        assert_eq!(latency.discarded, 1);
        assert_eq!(latency.undrawn, 1);
    }
}
