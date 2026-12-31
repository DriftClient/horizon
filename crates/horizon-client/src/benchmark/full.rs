//! `--benchmark full`: what a player meets, scene by scene. Stills and flights over terrain, then
//! crowds, containers and particles on a platform in the air, each with where its frame went.
use super::{
    Control, FLIGHT_SECONDS, Report, SCENES, SETTLE, flown, fps_metrics, frames_of, hold_scene,
    load_scene, near, time_passes, wait_loaded,
};
use horizon_hooks::benchmark::{Doing, Run, engine::set_run};
use horizon_threads::hotspots::{Hotspots, Watched};
use serde_json::Value;
use std::time::{Duration, Instant};

const STILL_SECONDS: f64 = 5.0;
/// How long the render thread is watched after a scene is measured, and how many functions of
/// those that take the most time are kept.
const WATCH: Duration = Duration::from_secs(2);
const FUNCTIONS: usize = 40;
/// Between telling whoever shows the benchmark that it measures and the first frame that counts:
/// what they draw anew then is no part of the scene.
const CALM: Duration = Duration::from_millis(300);
/// The first place is also looked at without the HUD and up into the sky, and the empty platform
/// with frames submitted in place.
const STEPS: u32 = (4 + SCENES.len() + BUILDS.len()) as u32;
/// Milliseconds from which a frame is felt: two of a 120 Hz display.
const SLOW: f64 = 16.0;
/// Over the benchmark seed's spawn: the platform's height, and the block its scenes start from.
const FLOOR: i32 = 289;
const X: i32 = -520;
const Z: i32 = 40;

/// The scenes on the platform: a name, and the commands that build it.
type Build = (&'static str, fn() -> Vec<String>);
const BUILDS: [Build; 6] = [
    ("empty", Vec::new),
    ("players", players),
    ("mobs", mobs),
    ("holograms", holograms),
    ("chests", chests),
    ("particles", particles),
];

/// A hundred of something, ten in a row, two blocks apart.
fn grid(entity: impl Fn(i32) -> String) -> Vec<String> {
    let at = |i: i32| {
        let (x, z) = (X - 9 + 2 * (i % 10), Z + 8 + 2 * (i / 10));
        format!("{x}.5 {} {z}.5", FLOOR + 1)
    };
    (0..100)
        .map(|i| entity(i).replacen('@', &at(i), 1))
        .collect()
}

/// The player model in full armour, as in a fight.
fn players() -> Vec<String> {
    const ARMOUR: &str = "head:{id:\"minecraft:diamond_helmet\"},chest:{id:\"minecraft:diamond_chestplate\"},legs:{id:\"minecraft:diamond_leggings\"},feet:{id:\"minecraft:diamond_boots\"},mainhand:{id:\"minecraft:diamond_sword\"}";
    grid(|_| {
        format!(
            "summon mannequin @ {{NoGravity:1b,Silent:1b,Rotation:[180f,0f],equipment:{{{ARMOUR}}}}}"
        )
    })
}

fn mobs() -> Vec<String> {
    const KINDS: [&str; 8] = [
        "husk", "creeper", "cow", "pig", "sheep", "chicken", "villager", "spider",
    ];
    grid(|i| {
        let kind = KINDS[i as usize % KINDS.len()];
        format!("summon {kind} @ {{NoAI:1b,NoGravity:1b,PersistenceRequired:1b,Silent:1b}}")
    })
}

/// A hundred holograms as servers stack them: an item and a block, a text of two lines, and an
/// invisible armour stand that only shows its name.
fn holograms() -> Vec<String> {
    let part = |up: &str, kind: &str, data: &str| {
        grid(|i| {
            let data = data.replace("NUMBER", &i.to_string());
            format!("summon {kind} @ {{{data}}}")
        })
        .into_iter()
        .map(|line| {
            line.replacen(
                &format!(" {} ", FLOOR + 1),
                &format!(" {}{up} ", FLOOR + 1),
                1,
            )
        })
        .collect::<Vec<_>>()
    };
    let small = |size: &str| {
        format!(
            "transformation:{{left_rotation:[0f,0f,0f,1f],right_rotation:[0f,0f,0f,1f],translation:[0f,0f,0f],scale:[{size}f,{size}f,{size}f]}}"
        )
    };
    [
        part(
            ".2",
            "armor_stand",
            "Invisible:1b,Marker:1b,NoGravity:1b,CustomNameVisible:1b,CustomName:{text:\"Server NUMBER: click to join\",color:\"gold\"}",
        ),
        part(
            ".6",
            "text_display",
            "billboard:\"center\",text:[{text:\"Players: NUMBER of 200\\n\",color:\"gray\"},{text:\"Online\",color:\"green\",bold:true}]",
        ),
        part(
            ".3",
            "block_display",
            &format!("block_state:{{Name:\"minecraft:crafting_table\"}},{}", small("0.3")),
        ),
        part(
            ".5",
            "item_display",
            "billboard:\"vertical\",item:{id:\"minecraft:diamond_sword\",count:1}",
        ),
    ]
    .concat()
}

/// Four walls of containers, one kind each.
fn chests() -> Vec<String> {
    let kinds = ["chest", "trapped_chest", "ender_chest", "white_shulker_box"];
    let wall = |(i, kind): (i32, &str)| {
        let z = Z + 10 + 4 * i;
        let (left, right) = (X - 12, X + 12);
        format!(
            "fill {left} {} {z} {right} {} {z} {kind}",
            FLOOR + 1,
            FLOOR + 8
        )
    };
    (0..).zip(kinds).map(wall).collect()
}

/// Flames, smoke and end rods from command blocks under the floor, the same every tick.
fn particles() -> Vec<String> {
    let kinds = [
        ("flame", 80, "0.01"),
        ("flame", 80, "0.01"),
        ("campfire_cosy_smoke", 4, "0"),
        ("end_rod", 40, "0.05"),
    ];
    let emitter = |(i, (kind, count, speed)): (i32, (&str, i32, &str))| {
        let (x, z) = (X - 8 + 2 * i, Z + 4);
        let (middle, up) = (Z + 20, FLOOR + 5);
        [
            format!(
                "setblock {x} {} {z} repeating_command_block{{Command:\"particle minecraft:{kind} {X} {up} {middle} 8 4 8 {speed} {count} force\"}}",
                FLOOR - 8
            ),
            format!("setblock {x} {} {z} redstone_block", FLOOR - 9),
        ]
    };
    (0..).zip(kinds).flat_map(emitter).collect()
}

/// Takes a scene away again.
fn clear() -> Vec<String> {
    let kill = "execute as @e[type=!minecraft:player] run kill @s".to_owned();
    let slab = |y: i32| {
        let (left, right, front, back) = (X - 24, X + 24, Z + 2, Z + 40);
        format!("fill {left} {y} {front} {right} {} {back} air", y + 9)
    };
    let slabs = [FLOOR - 9, FLOOR + 1].map(slab);
    [kill.clone()]
        .into_iter()
        .chain(slabs)
        .chain([kill])
        .collect()
}

/// Runs commands without waiting for one before asking for the next: one a tick would take
/// longer than the measurement.
fn commands(control: &Control, lines: &[String]) -> Result<(), String> {
    let asked = lines
        .iter()
        .map(|line| control.send(&format!("command {line}")))
        .collect::<Result<Vec<_>, _>>()?;
    for answer in asked {
        answer
            .recv_timeout(super::LOAD_LIMIT)
            .map_err(|_| "a command got no reply")?;
    }
    Ok(())
}

/// Tells whoever shows the benchmark ([`horizon_hooks::benchmark`]) how far it is. Gone, the
/// benchmark no longer runs.
struct Shown(Run);

impl Shown {
    fn new() -> Self {
        let run = Run {
            scene: "",
            step: 0,
            steps: STEPS,
            doing: Doing::Preparing,
        };
        set_run(Some(run));
        Self(run)
    }

    fn scene(&mut self, scene: &'static str) {
        self.0.scene = scene;
        self.0.step += 1;
        self.doing(Doing::Preparing);
    }

    fn doing(&mut self, doing: Doing) {
        self.0.doing = doing;
        // A game that ends here without a word can say where it was.
        let step = match doing {
            Doing::Preparing => "preparing",
            Doing::Measuring => "measuring",
            Doing::Profiling => "watching functions",
        };
        log::info!("Horizon: benchmark, {}: {step}", self.0.scene);
        set_run(Some(self.0));
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        set_run(None);
    }
}

/// Times the frames of what is in view, and what the processor did in them.
fn still(
    control: &Control,
    watched: Option<&Watched>,
    shown: &mut Shown,
    name: &'static str,
    report: &mut Report,
    steady: &mut Vec<(Instant, Instant)>,
) -> Result<(), String> {
    if !time_passes(control, name, report)? {
        std::thread::sleep(SETTLE);
    }
    // Only the frames of the window that is timed are announced as measured. A screen above the
    // engine counts the frames it sees while measuring, so settling, the report and the next
    // scene's commands must come outside it, or a few long frames of loading drag its numbers
    // far below the report's.
    std::thread::sleep(CALM);
    shown.doing(Doing::Measuring);
    let begin = Instant::now();
    let reply = control.call(&format!("bench {STILL_SECONDS} raw"))?;
    steady.push((begin, Instant::now()));
    shown.doing(Doing::Preparing);
    for (phase, ms) in reply["phases_avg_ms"].as_object().into_iter().flatten() {
        if let Some(ms) = ms.as_f64() {
            report.metric(&format!("cpu_phase.{name}.{phase}_ms"), &[ms]);
        }
    }
    let frames = frames_of(&reply, name, 0)?;
    stutter(report, name, &reply);
    fps_metrics(report, name, std::slice::from_ref(&frames));
    report.frames.push(frames);
    // Last, as watching has a cost of its own.
    if let Some(watched) = watched {
        shown.doing(Doing::Profiling);
        match watched.record(WATCH) {
            Ok(seen) => functions(name, seen, report),
            Err(e) => eprintln!("Horizon: {name} has no functions: {e}"),
        }
    }
    Ok(())
}

/// When the slowest frame came, in seconds from the start, and how many frames took over
/// [`SLOW`]. One right at the start is left from the scene before; many are a stutter.
fn stutter(report: &mut Report, scene: &str, reply: &Value) {
    let times = reply["frame_ms"].as_array().into_iter().flatten();
    let times: Vec<f64> = times.filter_map(Value::as_f64).collect();
    let Some((worst, slow)) = slowest(&times) else {
        return;
    };
    report.metric(&format!("slow_frames.{scene}.worst_at_s"), &[worst]);
    report.metric(&format!("slow_frames.{scene}.count"), &[slow as f64]);
}

fn slowest(times: &[f64]) -> Option<(f64, usize)> {
    let mut now = 0.0;
    let mut worst = (0.0, None);
    for ms in times {
        if *ms > worst.0 {
            worst = (*ms, Some(now / 1000.0));
        }
        now += ms;
    }
    let slow = times.iter().filter(|ms| **ms > SLOW).count();
    Some((worst.1?, slow))
}

/// Where the render thread was, by function, in percent: running it (`function_own`), and it or
/// what it called (`function_total`). A function is where it begins in its program.
fn functions(scene: &str, seen: Hotspots, report: &mut Report) {
    report.metric(&format!("function_samples.{scene}"), &[seen.samples as f64]);
    for function in seen.top(FUNCTIONS).functions {
        for (metric, share) in [
            ("function_own", function.own),
            ("function_total", function.total),
        ] {
            report.metric(
                &format!("{metric}.{scene}.{}", function.at),
                &[share * 100.0],
            );
        }
    }
}

pub(super) fn measure(
    control: &Control,
    watched: Option<&Watched>,
    report: &mut Report,
    steady: &mut Vec<(Instant, Instant)>,
) -> Result<(), String> {
    let mut shown = Shown::new();
    let quiet = [
        "gamerule send_command_feedback false",
        "gamerule command_block_output false",
        "gamerule advance_time false",
        "gamerule advance_weather false",
        "gamerule spawn_mobs false",
    ];
    commands(control, &quiet.map(str::to_owned))?;
    control.call("time 6000")?;

    for (place, (name, start, end, pitch)) in SCENES.into_iter().enumerate() {
        // The first place serves three more scenes, which come before its flight.
        shown.scene(if place == 0 { "ahead" } else { name });
        load_scene(control, name, start, end, pitch, report)?;
        if place == 0 {
            still(control, watched, &mut shown, "ahead", report, steady)?;
            control.call("key f1 tap")?;
            let bare = "ahead_without_hud";
            shown.scene(bare);
            still(control, watched, &mut shown, bare, report, steady)?;
            control.call("key f1 tap")?;
            control.call("look 0 -90")?;
            shown.scene("sky");
            still(control, watched, &mut shown, "sky", report, steady)?;
            shown.scene(name);
        }
        std::thread::sleep(CALM);
        shown.doing(Doing::Measuring);
        let flight = flown(control, start, end, FLIGHT_SECONDS, pitch, steady)?;
        shown.doing(Doing::Preparing);
        stutter(report, name, &flight);
        let frames = frames_of(&flight, name, 0)?;
        fps_metrics(report, name, std::slice::from_ref(&frames));
        report.frames.push(frames);
    }

    let stand = [
        f64::from(X) + 0.5,
        f64::from(FLOOR) + 9.0,
        f64::from(Z) + 0.5,
    ];
    let ahead = [stand[0], stand[1], stand[2] + 1.0];
    hold_scene(control, stand, ahead, 15.0)?;
    wait_loaded(control, near(stand))?;
    let floor = format!(
        "fill {} {FLOOR} {} {} {FLOOR} {} smooth_stone",
        X - 24,
        Z + 2,
        X + 24,
        Z + 40
    );
    for (name, build) in BUILDS {
        shown.scene(name);
        let mut lines = vec![floor.clone()];
        lines.extend(build());
        commands(control, &lines)?;
        still(control, watched, &mut shown, name, report, steady)?;
        if name == "empty" {
            let in_place = "empty_in_place";
            shown.scene(in_place);
            control.call("submit-thread off")?;
            let measured = still(control, watched, &mut shown, in_place, report, steady);
            control.call("submit-thread on")?;
            measured?;
        }
        commands(control, &clear())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_frames_say_when_they_came() {
        assert_eq!(slowest(&[]), None);
        assert_eq!(slowest(&[500.0, 2.0, 2.0]), Some((0.0, 1)));
        assert_eq!(slowest(&[500.0, 2.0, 700.0, 20.0]), Some((0.502, 3)));
    }

    #[test]
    fn every_scene_is_built_from_whole_commands() {
        for (name, build) in BUILDS {
            for line in build() {
                let word = line.split(' ').next().unwrap_or_default();
                assert!(
                    ["summon", "fill", "setblock"].contains(&word),
                    "{name}: {line}"
                );
                assert!(!line.contains('@'), "{name}: {line}");
                assert_eq!(
                    line.matches('{').count(),
                    line.matches('}').count(),
                    "{line}"
                );
            }
        }
        assert_eq!(players().len(), 100);
        assert_eq!(holograms().len(), 400);
        let lifted = |line: &String| line.contains(&format!(" {}.", FLOOR + 1));
        assert!(holograms().iter().all(lifted));
    }
}
