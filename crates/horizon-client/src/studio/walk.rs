//! Where the recorded player was at any moment of a part of a recording. A recorder writes their
//! place once a tick; between two of those this blends, so that a camera on the player moves as
//! evenly as the frames come and does not depend on when a frame, a tick or a packet falls.
use super::mcpr::TimestampedPacket;
use horizon_protocol::packets::play;

/// A tick in milliseconds.
const TICK: f64 = 50.0;
/// Steps further apart are not one movement: the player stood still and then moved on.
const APART: f64 = 2.5 * TICK;
/// Blocks in one step. More is a teleport, which is not blended.
const JUMP: f64 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

/// The steps in order of their time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walk(Vec<(f64, Pose)>);

/// `to` as the angle closest to `from`.
fn near(from: f32, to: f32) -> f32 {
    from + (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// A curve through `b` and `c` that comes from `a` and goes on to `d`.
fn curve([a, b, c, d]: [f32; 4], t: f32) -> f32 {
    let (into, out) = ((c - a) * 0.5, (d - b) * 0.5);
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * b
        + (t3 - 2.0 * t2 + t) * into
        + (3.0 * t2 - 2.0 * t3) * c
        + (t3 - t2) * out
}

impl Walk {
    /// Of the packets that place the player; others and relative ones are left out.
    pub fn of(packets: &[TimestampedPacket]) -> Self {
        let mut steps: Vec<(f64, Pose)> = Vec::new();
        for packet in packets {
            let Ok(play::Clientbound::PlayerPosition(p)) =
                play::Clientbound::decode(packet.id, &packet.payload)
            else {
                continue;
            };
            let sane = p.position.iter().all(|n| n.is_finite())
                && p.yaw.is_finite()
                && p.pitch.is_finite();
            if p.relatives != 0 || !sane {
                continue;
            }
            let at = f64::from(packet.timestamp_ms);
            let yaw = steps
                .last()
                .map_or(p.yaw, |(_, last)| near(last.yaw, p.yaw));
            let pose = Pose {
                position: p.position,
                yaw,
                pitch: p.pitch,
            };
            match steps.last_mut() {
                Some((last, old)) if *last >= at => *old = pose,
                _ => steps.push((at, pose)),
            }
        }
        Self(steps)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Where the player is at this millisecond of the recording.
    pub fn at(&self, ms: f64) -> Option<Pose> {
        let after = self.0.partition_point(|(at, _)| *at <= ms);
        let Some(before) = after.checked_sub(1) else {
            return self.0.first().map(|(_, pose)| *pose);
        };
        let (from, a) = self.0[before];
        let Some(&(to, b)) = self.0.get(after) else {
            return Some(a);
        };
        let far = (0..3).any(|i| (a.position[i] - b.position[i]).abs() > JUMP);
        // Who stood still moves in the tick before the step is written.
        let start = if to - from > APART { to - TICK } else { from };
        if far || ms <= start {
            return Some(a);
        }
        let t = (ms - start) / (to - start);
        let position = [0, 1, 2].map(|i| a.position[i] + (b.position[i] - a.position[i]) * t);
        // Turning goes on through a step, or the view would change its speed 20 times a second.
        let beside = |other: Option<&(f64, Pose)>, of: f64, or: Pose| {
            let close = other.filter(|(at, _)| (at - of).abs() <= APART);
            close.map_or(or, |(_, pose)| *pose)
        };
        let earlier = beside(before.checked_sub(1).and_then(|i| self.0.get(i)), from, a);
        let later = beside(self.0.get(after + 1), to, b);
        let t = t as f32;
        Some(Pose {
            position,
            yaw: curve([earlier.yaw, a.yaw, b.yaw, later.yaw], t),
            pitch: curve([earlier.pitch, a.pitch, b.pitch, later.pitch], t).clamp(-90.0, 90.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_protocol::ids::play::clientbound::PLAYER_POSITION;

    fn step(at: u32, x: f64, yaw: f32) -> TimestampedPacket {
        let packet = play::Clientbound::PlayerPosition(play::PlayerPosition {
            teleport: 0,
            position: [x, 64.0, 0.0],
            delta: [0.0; 3],
            yaw,
            pitch: 0.0,
            relatives: 0,
        });
        // The id comes first, in the one byte of a small VarInt.
        let body = packet.encode();
        assert_eq!(i32::from(body[0]), PLAYER_POSITION);
        TimestampedPacket {
            timestamp_ms: at,
            id: PLAYER_POSITION,
            payload: body[1..].into(),
        }
    }

    #[test]
    fn a_steady_walk_is_even_at_any_frame_rate() {
        // As recorded: a tick is a millisecond early or late now and then.
        let steps: Vec<_> = (0..40)
            .map(|i| step(21 + i * 50 + i % 2, f64::from(i) * 0.25, i as f32 * 9.0))
            .collect();
        let walk = Walk::of(&steps);
        let frames: Vec<Pose> = (20..230)
            .filter_map(|i| walk.at(f64::from(i) * 7.0))
            .collect();
        for pair in frames.windows(2) {
            let moved = pair[1].position[0] - pair[0].position[0];
            assert!((moved - 0.035).abs() < 0.002, "{moved}");
            let turned = pair[1].yaw - pair[0].yaw;
            assert!((turned - 1.26).abs() < 0.08, "{turned}");
        }
    }

    #[test]
    fn standing_still_teleports_and_full_turns_are_not_blended() {
        let walk = Walk::of(&[
            step(0, 0.0, 170.0),
            step(1000, 1.0, -170.0),
            step(1050, 500.0, -170.0),
        ]);
        assert_eq!(walk.at(900.0).unwrap().position[0], 0.0);
        let half = walk.at(975.0).unwrap();
        assert!((half.position[0] - 0.5).abs() < 1e-9 && (half.yaw - 180.0).abs() < 2.0);
        assert_eq!(walk.at(1049.0).unwrap().position[0], 1.0);
        assert_eq!(walk.at(1050.0).unwrap().position[0], 500.0);
        assert_eq!(walk.at(9e9).unwrap().position[0], 500.0);
        assert_eq!(Walk::default().at(0.0), None);
    }
}
