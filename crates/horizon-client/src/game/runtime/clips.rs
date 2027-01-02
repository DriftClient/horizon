//! Clips (`horizon_hooks::clips`): the background recording they are cut from, the player of
//! them with its cameras, and the hidden game that films one (`--render-clip`).
use super::control::ControlCamera;
use super::replay::StudioRecordError;
use super::{Game, Result, Screen};
use horizon_client::camera::CameraType;
use horizon_client::studio::spline::{CameraKeyframe, CameraTrack, EvaluatedPose};
use horizon_client::studio::walk::{Pose, Walk};
use horizon_core::geometry::Vec3;
use horizon_hooks::clips::{self, Ask, Camera, Play, Playing};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use winit::keyboard::KeyCode;

/// A recording starts this long after the world is there, when its chunks have come.
const SETTLE: Duration = Duration::from_secs(3);
/// After one that failed.
const AGAIN: Duration = Duration::from_secs(60);
/// A recording's length. A longer one takes longer to open and holds more disk for each clip.
const LENGTH: Duration = Duration::from_secs(15 * 60);
/// How long a recording's file may take to be written, and a replay to open.
const PATIENCE: Duration = Duration::from_secs(60);
/// Files of recordings; only these are ever deleted here.
const PREFIX: &str = "session-";
/// Blocks a second of the free camera.
const PACE: f64 = 10.0;
/// Two places on the path closer than this are one.
const NEAR: u32 = 250;
/// A clip is no shorter than this.
const SHORTEST: u32 = 200;
/// Changes that can be taken back.
const CHANGES: usize = 100;
/// A frame can go this far past the end before it stops there.
const PAST: u32 = 250;
/// How much of the recording around a clip the player's way is read of, in milliseconds.
const AROUND: u32 = 60_000;
/// After a jump in time the world runs on for so long, also while the clip is paused: what moves
/// takes a few ticks to where the recording has it.
const SETTLES: Duration = Duration::from_millis(250);

/// A clip's file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Scene {
    #[serde(default)]
    name: String,
    /// File name of the recording beside it.
    recording: String,
    from: u32,
    to: u32,
    #[serde(default)]
    world: String,
    /// Seconds since 1970.
    #[serde(default)]
    at: u64,
    /// A place in [`Camera::ALL`].
    #[serde(default)]
    camera: usize,
    #[serde(default)]
    hide: bool,
    #[serde(default)]
    places: Vec<CameraKeyframe>,
    /// Only in the job of a hidden game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    film: Option<Film>,
}

/// What to make of a clip.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Film {
    /// Folder below `exports/`.
    name: String,
    size: [u32; 2],
    fps: u32,
    /// A video through the encoder, else a picture of each frame.
    video: bool,
}

impl Scene {
    fn read(file: &Path) -> std::io::Result<Self> {
        let scene: Self = serde_json::from_slice(&std::fs::read(file)?)?;
        let plain = scene.recording.starts_with(PREFIX)
            && scene.recording.ends_with(".mcpr")
            && !scene.recording.contains(['/', '\\', ':']);
        let sane = scene.from < scene.to
            && scene.places.iter().all(|place| {
                let numbers = [place.yaw, place.pitch, place.roll, place.fov];
                place.position.iter().all(|n| n.is_finite())
                    && numbers.iter().all(|n| n.is_finite())
            });
        if plain && sane {
            Ok(scene)
        } else {
            Err(std::io::ErrorKind::InvalidData.into())
        }
    }

    /// A whole file or the old one.
    fn write(&self, file: &Path) -> std::io::Result<()> {
        let new = file.with_extension("json.new");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(new, file)
    }

    fn camera(&self) -> Camera {
        Camera::ALL.get(self.camera).copied().unwrap_or_default()
    }

    /// The camera on its path. The track counts in milliseconds, and a frame may be shorter.
    fn on_path(&self, at: f64) -> Option<EvaluatedPose> {
        let track = self.track();
        let (a, b) = (track.evaluate(at as u32)?, track.evaluate(at as u32 + 1)?);
        let t = at.fract();
        let mix = |a: f32, b: f32| a + (b - a) * t as f32;
        Some(EvaluatedPose {
            position: a.position.lerp(b.position, t),
            yaw: a.yaw + ((b.yaw - a.yaw + 180.0).rem_euclid(360.0) - 180.0) * t as f32,
            pitch: mix(a.pitch, b.pitch),
            roll: mix(a.roll, b.roll),
            fov: mix(a.fov, b.fov),
        })
    }

    fn track(&self) -> CameraTrack {
        let mut track = CameraTrack::new();
        for place in &self.places {
            track.insert(place.clone());
        }
        track
    }
}

/// The clip that plays.
struct Shown {
    play: Play,
    scene: Scene,
    free: ControlCamera,
    hid: bool,
    /// Where the player went, and the part of the recording that is of.
    walk: Walk,
    of: (u32, u32),
    settles: Option<Instant>,
    /// The time in the last frame.
    before: u32,
    /// Its screen was closed by who watches, to fly or to look without it.
    away: bool,
    undo: Vec<Cut>,
    redo: Vec<Cut>,
}

/// Whether the screen `wanted` over a clip is gone though nobody closed it. `here` is the one
/// that is there.
fn lost_screen(wanted: &str, here: Option<&str>, away: bool) -> bool {
    !wanted.is_empty() && !away && here != Some(wanted)
}

/// What can be taken back: the clip's ends and its path.
#[derive(Clone, Debug, PartialEq)]
struct Cut(u32, u32, Vec<CameraKeyframe>);

impl Cut {
    fn of(scene: &Scene) -> Self {
        Self(scene.from, scene.to, scene.places.clone())
    }

    fn back_to(self, scene: &mut Scene) {
        (scene.from, scene.to, scene.places) = (self.0, self.1, self.2);
    }
}

/// One whose recording is waited for, or that the title screen has to come up for.
struct Opening {
    play: Play,
    scene: Scene,
    since: Instant,
    asked: bool,
}

#[derive(Default)]
pub struct Clips {
    /// The recording that runs.
    recording: Option<PathBuf>,
    /// When the next one may start.
    due: Option<Instant>,
    sweep: Option<Instant>,
    opening: Option<Opening>,
    shown: Option<Shown>,
    flown: Option<Instant>,
    /// The job of a hidden game, and whether it films.
    job: Option<PathBuf>,
    filming: bool,
    told: Option<Instant>,
}

impl Clips {
    /// A clip plays.
    pub(super) fn shown(&self) -> bool {
        self.shown.is_some()
    }

    /// This game is hidden and films this clip, then it ends.
    pub(super) fn filming(job: Option<PathBuf>) -> Self {
        Self {
            job,
            ..Self::default()
        }
    }
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as u64
}

/// Delete recordings no clip is of. `but` is still written to.
fn sweep(folder: &Path, but: Option<&Path>) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files: Vec<PathBuf> = files.map(|entry| entry.path()).collect();
    let mut used = HashSet::new();
    for file in &files {
        if file.extension().is_some_and(|ending| ending == "json") {
            match Scene::read(file) {
                Ok(scene) => used.insert(scene.recording),
                // What cannot be read may be of any of them.
                Err(_) => return,
            };
        }
    }
    for file in files {
        let name = file.file_name().and_then(|name| name.to_str());
        let ours = name.filter(|n| n.starts_with(PREFIX) && n.ends_with(".mcpr"));
        if ours.is_some_and(|name| !used.contains(name)) && Some(&*file) != but {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// The free camera after `seconds` of these keys.
fn flown(mut camera: ControlCamera, held: impl Fn(KeyCode) -> bool, seconds: f64) -> ControlCamera {
    let axis = |plus, minus| f64::from(u8::from(held(plus))) - f64::from(u8::from(held(minus)));
    let (ahead, side) = (
        axis(KeyCode::KeyW, KeyCode::KeyS),
        axis(KeyCode::KeyA, KeyCode::KeyD),
    );
    let up = axis(KeyCode::Space, KeyCode::ShiftLeft);
    let fast = if held(KeyCode::ControlLeft) { 4.0 } else { 1.0 };
    let step = PACE * fast * seconds;
    let (sin, cos) = f64::from(camera.yaw).to_radians().sin_cos();
    camera.position.x += (side * cos - ahead * sin) * step;
    camera.position.y += up * step;
    camera.position.z += (ahead * cos + side * sin) * step;
    camera
}

impl Game<'_> {
    fn clips_folder() -> PathBuf {
        Self::game_dir().join("clips")
    }

    /// Runs on every frame, the title screen's included.
    pub(in crate::game) fn tick_clips(&mut self) -> Result<()> {
        // A second session in this window has no clips of its own.
        if horizon_hooks::seat() != 0 {
            return Ok(());
        }
        if self.clips.job.is_some() {
            return self.tick_film();
        }
        self.record_for_clips();
        for seconds in clips::engine::marks() {
            let done = self.mark_clip(seconds);
            if let Err(error) = &done {
                log::warn!("No clip: {error}");
            }
            clips::engine::tell(|now| match done {
                Ok(()) => now.marked += 1,
                Err(_) => now.failed += 1,
            });
        }
        if let Some(play) = clips::engine::take_play() {
            match Scene::read(&play.file) {
                Ok(scene) => self.open_clip(play, scene),
                Err(error) => log::warn!("Not a clip: {error}"),
            }
        }
        self.show_opened_clip()?;
        for ask in clips::engine::asks() {
            self.do_with_clip(ask);
        }
        self.follow_clip();
        Ok(())
    }

    fn record_for_clips(&mut self) {
        let now = Instant::now();
        let folder = Self::clips_folder();
        if self.clips.sweep.is_some_and(|at| at <= now) {
            self.clips.sweep = None;
            let but = self.clips.recording.clone();
            let _ = std::thread::Builder::new()
                .name("clips-sweep".into())
                .spawn(move || sweep(&folder, but.as_deref()));
        }
        let there = self.player.is_some() && self.title.is_none() && !self.loading_screen_up();
        let wanted = clips::engine::wanted()
            && there
            && !self.replay.playing()
            && self.clips.opening.is_none();
        let status = self
            .remote
            .as_ref()
            .and_then(|remote| remote.session.recorder_status());
        // Somebody may record by command; that one is theirs.
        let ours = status
            .as_ref()
            .filter(|status| Some(&status.path) == self.clips.recording.as_ref());
        if let Some(status) = ours {
            let over = status.elapsed >= LENGTH;
            if !status.active || over || !wanted {
                if let Some(error) = &status.error {
                    log::warn!("The recording for clips stopped: {error}");
                }
                self.clips.due = Some(now + if status.active { Duration::ZERO } else { AGAIN });
                self.end_clips_recording();
            }
        } else {
            // The world it was of is gone, and its file is being finished.
            if self.clips.recording.take().is_some() {
                self.clips.sweep = Some(now + PATIENCE);
            }
            if !wanted || status.is_some() {
                self.clips.due = None;
            } else if now >= *self.clips.due.get_or_insert(now + SETTLE) {
                let folder = Self::clips_folder();
                let name = format!("{PREFIX}{}.mcpr", now_ms());
                match self.begin_studio_recording(&folder, &name) {
                    Ok(path) => self.clips.recording = Some(path),
                    Err(StudioRecordError::Active) => {}
                    Err(error) => log::warn!("Nothing is recorded for clips: {error}"),
                }
                self.clips.due = Some(now + AGAIN);
            }
        }
        let since = ours_since(self);
        clips::engine::tell(|now| now.recording = since);
    }

    fn end_clips_recording(&mut self) {
        if self.clips.recording.take().is_none() {
            return;
        }
        if let Some(remote) = &self.remote {
            remote.session.stop_recording_in_background(|result| {
                if let Err(error) = result {
                    log::warn!("A recording for clips could not be finished: {error}");
                }
            });
        }
        self.clips.sweep = Some(Instant::now() + PATIENCE);
    }

    fn mark_clip(&mut self, seconds: u32) -> std::io::Result<()> {
        let gone = || std::io::Error::other("nothing is being recorded");
        let to = ours_since(self).ok_or_else(gone)? as u32;
        let recording = self.clips.recording.as_ref().ok_or_else(gone)?;
        let recording = recording.file_name().and_then(|name| name.to_str());
        let world = horizon_hooks::shaders::place().map(|place| place.world.to_string());
        let at = now_ms();
        let scene = Scene {
            recording: recording.ok_or_else(gone)?.to_owned(),
            from: to.saturating_sub(seconds.saturating_mul(1000)),
            to: to.max(1),
            world: world.unwrap_or_default(),
            at: at / 1000,
            ..Scene::default()
        };
        let file = Self::clips_folder().join(format!("clip-{at}.json"));
        scene.write(&file)?;
        self.picture_clip(&file);
        Ok(())
    }

    /// Keep the next frame beside the clip, for lists of them: `clip-1.png` of `clip-1.json`.
    fn picture_clip(&mut self, file: &Path) {
        // The player's own screenshot goes first; a clip can do without a picture.
        if let Some(renderer) = self.renderer.as_mut().filter(|r| r.screenshot.is_none()) {
            renderer.screenshot = Some(horizon_client::gfx::ScreenshotRequest {
                path: file.with_extension("png"),
                size: None,
                scaled: false,
                background: true,
            });
        }
    }

    fn open_clip(&mut self, play: Play, scene: Scene) {
        let file = Self::clips_folder().join(&scene.recording);
        if self.clips.recording.as_ref() == Some(&file) {
            self.end_clips_recording();
        }
        self.leave_clip();
        self.clips.opening = Some(Opening {
            play,
            scene,
            since: Instant::now(),
            asked: false,
        });
    }

    /// Goes on with a clip that is being opened.
    fn show_opened_clip(&mut self) -> Result<()> {
        let Some(opening) = &mut self.clips.opening else {
            clips::engine::tell(|now| now.opening = false);
            return Ok(());
        };
        clips::engine::tell(|now| now.opening = true);
        if opening.since.elapsed() > PATIENCE {
            log::warn!("The clip could not be opened in time");
            self.clips.opening = None;
            return Ok(());
        }
        if !opening.asked {
            let file = Self::clips_folder().join(&opening.scene.recording);
            if !file.is_file() {
                return Ok(());
            }
            opening.asked = true;
            let answer = self.open_studio_replay(&file.to_string_lossy())?;
            if answer["ok"] != true {
                log::warn!("The clip could not be opened: {}", answer["error"]);
                self.clips.opening = None;
            }
            return Ok(());
        }
        if !self.replay.playing() || self.screen != Screen::Playing || self.loading_screen_up() {
            return Ok(());
        }
        let Some(Opening { play, scene, .. }) = self.clips.opening.take() else {
            return Ok(());
        };
        self.seek_studio_replay(scene.from)?;
        self.clips.shown = Some(Shown {
            free: self.clip_view(),
            hid: self.ui.hide_gui,
            play,
            scene,
            walk: Walk::default(),
            of: (0, 0),
            settles: Some(Instant::now() + SETTLES),
            before: 0,
            away: false,
            undo: Vec::new(),
            redo: Vec::new(),
        });
        self.read_walk();
        self.show_clip_screen();
        Ok(())
    }

    /// Read where the player went around the clip, unless that is known.
    fn read_walk(&mut self) {
        let Some(shown) = &self.clips.shown else {
            return;
        };
        let (from, to) = (shown.scene.from, shown.scene.to);
        if !shown.walk.is_empty() && shown.of.0 <= from && to <= shown.of.1 {
            return;
        }
        let of = (from.saturating_sub(AROUND), to.saturating_add(AROUND));
        let walk = self.replay.edit_driver().map(|driver| driver.walk(of.0, of.1));
        if let (Some(Ok(walk)), Some(shown)) = (walk, &mut self.clips.shown) {
            (shown.walk, shown.of) = (walk, of);
        }
    }

    /// Exactly where the player of the clip is now.
    pub(in crate::game) fn clip_pose(&self) -> Option<Pose> {
        let shown = self.clips.shown.as_ref()?;
        let at = self.replay.export_driver()?.position_ms_f64();
        let known = f64::from(shown.of.0)..=f64::from(shown.of.1);
        known.contains(&at).then(|| shown.walk.at(at))?
    }

    /// The time the world of a clip gets for a frame that took `elapsed`: it stands when the clip
    /// does, and is as slow or fast.
    pub(in crate::game) fn clip_time(&self, elapsed: Duration) -> Duration {
        let Some(shown) = &self.clips.shown else {
            return elapsed;
        };
        if shown.settles.is_some_and(|until| Instant::now() < until) {
            return elapsed;
        }
        let driver = self.replay.driver.as_ref().filter(|driver| !driver.is_paused());
        driver.map_or(Duration::ZERO, |driver| elapsed.mul_f64(driver.speed()))
    }

    fn show_clip_screen(&mut self) {
        let screen = self.clips.shown.as_mut().and_then(|shown| {
            shown.away = false;
            horizon_hooks::screens::engine::all()
                .iter()
                .copied()
                .find(|screen| screen.id() == shown.play.screen)
        });
        if let Some(screen) = screen {
            self.open_overlay_screen(screen);
        }
    }

    /// The present view as a camera.
    fn clip_view(&mut self) -> ControlCamera {
        let (at, yaw, pitch) =
            self.camera_view(1.0)
                .unwrap_or((glam::DVec3::ZERO, self.yaw, self.pitch));
        let (at, yaw, pitch) = match self.control_camera {
            Some(camera) => (
                glam::DVec3::new(camera.position.x, camera.position.y, camera.position.z),
                camera.yaw,
                camera.pitch,
            ),
            None => (at, yaw, pitch),
        };
        ControlCamera {
            position: Vec3::new(at.x, at.y, at.z),
            yaw,
            pitch,
            roll: None,
            fov: Some(self.settings.fov.clamp(1.0, 179.0)),
        }
    }

    fn do_with_clip(&mut self, ask: Ask) {
        let Some((from, to)) = self
            .clips
            .shown
            .as_ref()
            .map(|shown| (shown.scene.from, shown.scene.to))
        else {
            return;
        };
        let at = self.clip_at();
        match ask {
            Ask::Close => {
                self.leave_clip();
                self.close_studio_replay();
                return;
            }
            Ask::Pause(pause) => {
                // Play at the end of the clip starts anew, and at that of the recording.
                let length = self.replay.driver.as_ref().map_or(0, |d| d.duration_ms());
                if !pause && ((to..to + PAST).contains(&at) || at >= length) {
                    self.seek_clip(from);
                }
                if let Some(driver) = self.replay.driver.as_mut() {
                    driver.set_paused(pause);
                }
                return;
            }
            Ask::Speed(speed) => {
                if let Some(driver) = self.replay.driver.as_mut() {
                    driver.set_speed(f64::from(speed.clamp(0.1, 4.0)));
                }
                return;
            }
            Ask::Seek(at) => return self.seek_clip(at),
            _ => {}
        }
        let view = self.clip_view();
        let length = self.replay.driver.as_ref().map_or(0, |d| d.duration_ms());
        let Some(shown) = &mut self.clips.shown else {
            return;
        };
        let scene = &mut shown.scene;
        let old = Cut::of(scene);
        match ask {
            Ask::Undo => match shown.undo.pop() {
                Some(cut) => {
                    shown.redo.push(old.clone());
                    cut.back_to(scene);
                }
                None => return,
            },
            Ask::Redo => match shown.redo.pop() {
                Some(cut) => {
                    shown.undo.push(old.clone());
                    cut.back_to(scene);
                }
                None => return,
            },
            Ask::Camera(camera) => {
                if camera == Camera::Free && scene.camera() != Camera::Free {
                    shown.free = view;
                }
                scene.camera = Camera::ALL.iter().position(|c| *c == camera).unwrap_or(0);
            }
            Ask::SetPlace => {
                let mut track = scene.track();
                track.remove_near(at, NEAR);
                let position = [view.position.x, view.position.y, view.position.z];
                let fov = view.fov.unwrap_or(70.0);
                track.insert(CameraKeyframe::new(at, position, view.yaw, view.pitch, fov));
                scene.places = track.keyframes;
            }
            Ask::DropPlace => {
                let nearest = (scene.places.iter()).min_by_key(|place| place.time_ms.abs_diff(at));
                if let Some(time) = nearest.map(|place| place.time_ms) {
                    scene.places.retain(|place| place.time_ms != time);
                }
            }
            Ask::Hide(hide) => scene.hide = hide,
            Ask::DropPlaceAt(time) => scene.places.retain(|place| place.time_ms != time),
            Ask::MovePlace(from, to) => {
                let taken = scene.places.iter().any(|place| place.time_ms == to);
                let place = scene.places.iter_mut().find(|place| place.time_ms == from);
                let Some(place) = place.filter(|_| !taken) else {
                    return;
                };
                place.time_ms = to;
                scene.places.sort_by_key(|place| place.time_ms);
            }
            Ask::Start if at + SHORTEST <= scene.to => scene.from = at,
            Ask::End if at >= scene.from + SHORTEST => scene.to = at,
            Ask::Range(from, to) if from.saturating_add(SHORTEST) <= to && to <= length => {
                (scene.from, scene.to) = (from, to);
            }
            _ => return,
        }
        if !matches!(ask, Ask::Undo | Ask::Redo) && old != Cut::of(scene) {
            shown.redo.clear();
            shown.undo.push(old);
            let many = shown.undo.len().saturating_sub(CHANGES);
            shown.undo.drain(..many);
        }
        let (scene, file) = (scene.clone(), shown.play.file.clone());
        // What the crate above wrote into it in the meantime stays: only the name is its own.
        let name = Scene::read(&file).map(|old| old.name);
        let scene = Scene {
            name: name.unwrap_or_else(|_| scene.name.clone()),
            ..scene
        };
        if let Err(error) = scene.write(&file) {
            log::warn!("The clip could not be kept: {error}");
        }
        self.read_walk();
    }

    fn clip_at(&self) -> u32 {
        let driver = self.replay.driver.as_ref();
        driver.map_or(0, |driver| driver.position_ms())
    }

    fn seek_clip(&mut self, at: u32) {
        let length = self.replay.driver.as_ref().map_or(0, |d| d.duration_ms());
        if let Err(error) = self.seek_studio_replay(at.min(length)) {
            log::warn!("The clip could not be moved: {error}");
        }
        if let Some(shown) = &mut self.clips.shown {
            shown.settles = Some(Instant::now() + SETTLES);
        }
    }

    /// Its screen closed itself, as who watches wanted.
    pub(in crate::game) fn clip_screen_closed(&mut self, id: &str) {
        if let Some(shown) = self.clips.shown.as_mut().filter(|shown| shown.play.screen == id) {
            shown.away = true;
        }
    }

    /// What a recorded server opens or closes takes the clip's screen away: a container, a
    /// respawn, a death. Bring it back.
    fn keep_clip_screen(&mut self) {
        let here = match self.screen {
            Screen::Overlay(id) => Some(id),
            _ => None,
        };
        let lost = self
            .clips
            .shown
            .as_ref()
            .is_some_and(|shown| lost_screen(&shown.play.screen, here, shown.away));
        if lost && self.export.is_none() && !self.loading_screen_up() {
            self.show_clip_screen();
        }
    }

    /// Cameras and the clip's end, and what the crate above hears of it.
    fn follow_clip(&mut self) {
        if self.clips.shown.is_none() {
            return;
        }
        if !self.replay.playing() {
            self.leave_clip();
            return;
        }
        self.keep_clip_screen();
        let at = self.clip_at();
        let now = Instant::now();
        let since = self.clips.flown.replace(now);
        let seconds = since.map_or(0.0, |since| now.duration_since(since).as_secs_f64());
        let flying = self.screen == Screen::Playing;
        let Some(shown) = &mut self.clips.shown else {
            return;
        };
        if flying && shown.scene.camera() == Camera::Free {
            let held = |key| self.physical_keys.contains(&key);
            shown.free = flown(shown.free, held, seconds.min(0.1));
        }
        // Only on the way over it: who looks behind the clip's end may go on there.
        let over = std::mem::replace(&mut shown.before, at) < shown.scene.to && at >= shown.scene.to;
        if over
            && self.export.is_none()
            && let Some(driver) = self.replay.driver.as_mut()
            && !driver.is_paused()
        {
            driver.set_paused(true);
        }
        self.aim_clip_camera();
        let (driver, shown) = (self.replay.driver.as_ref(), self.clips.shown.as_ref());
        let playing = driver.zip(shown).map(|(driver, shown)| {
            let mut playing = Playing::default();
            playing.file.clone_from(&shown.play.file);
            // A frame goes a little past the end before it stops there.
            let stopped = driver.is_paused() && (shown.scene.to..shown.scene.to + PAST).contains(&at);
            let at = if stopped { shown.scene.to } else { at };
            (playing.at, playing.length) = (at, driver.duration_ms());
            (playing.from, playing.to) = (shown.scene.from, shown.scene.to);
            (playing.paused, playing.speed) = (driver.is_paused(), driver.speed() as f32);
            (playing.camera, playing.hide) = (shown.scene.camera(), shown.scene.hide);
            playing.places = shown.scene.places.iter().map(|p| p.time_ms).collect();
            (playing.undo, playing.redo) = (!shown.undo.is_empty(), !shown.redo.is_empty());
            playing
        });
        clips::engine::tell(|now| now.playing = playing);
    }

    fn aim_clip_camera(&mut self) {
        let driver = self.replay.export_driver();
        let at = driver.map_or(0.0, |driver| driver.position_ms_f64());
        let Some(shown) = &self.clips.shown else {
            return;
        };
        let (kind, camera) = match shown.scene.camera() {
            Camera::Eyes => (CameraType::FirstPerson, None),
            Camera::Behind => (CameraType::ThirdPersonBack, None),
            Camera::Front => (CameraType::ThirdPersonFront, None),
            Camera::Free => (CameraType::ThirdPersonBack, Some(shown.free)),
            Camera::Path => match shown.scene.on_path(at) {
                Some(pose) => (
                    CameraType::ThirdPersonBack,
                    Some(ControlCamera {
                        position: Vec3::new(pose.position.x, pose.position.y, pose.position.z),
                        yaw: pose.yaw,
                        pitch: pose.pitch,
                        roll: None,
                        fov: Some(pose.fov),
                    }),
                ),
                None => (CameraType::FirstPerson, None),
            },
        };
        self.ui.hide_gui = shown.scene.hide;
        (self.camera_type, self.control_camera) = (kind, camera);
    }

    fn leave_clip(&mut self) {
        if let Some(shown) = self.clips.shown.take() {
            self.ui.hide_gui = shown.hid;
            self.control_camera = None;
        }
        self.clips.flown = None;
        clips::engine::tell(|now| now.playing = None);
    }

    /// The mouse turns the free camera; false when there is none to turn.
    pub(in crate::game) fn clip_look(&mut self, x: f64, y: f64) -> bool {
        let Some(shown) = &mut self.clips.shown else {
            return false;
        };
        // `Entity.turn`.
        shown.free.yaw += x as f32 * 0.15;
        shown.free.pitch = (shown.free.pitch + y as f32 * 0.15).clamp(-90.0, 90.0);
        true
    }

    /// Escape in a clip brings its screen back. False when no clip plays.
    pub(in crate::game) fn clip_escape(&mut self) -> bool {
        let shown = self.clips.shown.is_some();
        if shown {
            self.show_clip_screen();
        }
        shown
    }

    /// Films the clip of a hidden game's job, and ends the game.
    fn tick_film(&mut self) -> Result<()> {
        let Some(job) = self.clips.job.clone() else {
            return Ok(());
        };
        if self.clips.filming {
            self.aim_clip_camera();
            if self.clips.told.is_none_or(|at| at.elapsed() >= Duration::from_millis(250)) {
                self.clips.told = Some(Instant::now());
                let status = self.frame_export_command(&["status"])?;
                tell_film(&job, &status);
            }
            return Ok(());
        }
        if self.clips.shown.is_none() {
            if self.clips.opening.is_none() {
                let scene = match Scene::read(&job) {
                    Ok(scene) if scene.film.is_some() => scene,
                    _ => film_failed(&job, "the clip cannot be read"),
                };
                let play = Play {
                    file: job.clone(),
                    screen: String::new(),
                };
                self.open_clip(play, scene);
            }
            self.show_opened_clip()?;
            if self.clips.opening.is_none() && self.clips.shown.is_none() {
                film_failed(&job, "the recording cannot be opened");
            }
            return Ok(());
        }
        let shown = self.clips.shown.as_ref();
        let Some((scene, film)) = shown.and_then(|s| Some((&s.scene, s.scene.film.clone()?)))
        else {
            return Ok(());
        };
        let length = u64::from(scene.to - scene.from);
        let frames = (length * u64::from(film.fps)).div_ceil(1000).max(1);
        let hide = scene.hide;
        self.aim_clip_camera();
        let size = format!("{}x{}", film.size[0], film.size[1]);
        let (fps, frames) = (film.fps.to_string(), frames.to_string());
        let format = if film.video { "encoder" } else { "png" };
        let mut words = vec![
            "start", &*film.name, "--size", &*size, "--fps", &*fps, "--frames", &*frames,
            "--format", format,
        ];
        if !hide {
            words.push("--hud");
        }
        match self.frame_export_command(&words) {
            Ok(_) => self.clips.filming = true,
            Err(error) => film_failed(&job, &error.to_string()),
        }
        Ok(())
    }

    /// An export ended; for a hidden game that was all.
    pub(in crate::game) fn film_ended(&self, event: &Value) {
        if let Some(job) = self.clips.job.as_ref().filter(|_| self.clips.filming) {
            tell_film(job, event);
            std::process::exit(0);
        }
    }
}

/// How long the recording for clips has run.
fn ours_since(game: &Game<'_>) -> Option<u64> {
    let ours = game.clips.recording.as_ref()?;
    let status = game.remote.as_ref()?.session.recorder_status()?;
    (status.active && status.path == *ours).then(|| status.elapsed.as_millis() as u64)
}

/// Write how far it is beside the job, for whoever started this game.
fn tell_film(job: &Path, status: &Value) {
    let new = job.with_extension("progress.new");
    if std::fs::write(&new, status.to_string()).is_ok() {
        let _ = std::fs::rename(&new, job.with_extension("progress"));
    }
}

fn film_failed(job: &Path, why: &str) -> ! {
    tell_film(job, &json!({ "state": "failed", "error": why }));
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(recording: &str) -> Scene {
        Scene {
            recording: recording.to_owned(),
            from: 1_000,
            to: 31_000,
            ..Scene::default()
        }
    }

    #[test]
    fn only_recordings_no_clip_is_of_are_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        for name in ["session-1.mcpr", "session-2.mcpr", "session-3.mcpr", "mine.mcpr"] {
            std::fs::write(at(name), b"x").unwrap();
        }
        scene("session-1.mcpr").write(&at("clip-1.json")).unwrap();
        sweep(folder.path(), Some(&at("session-3.mcpr")));
        assert!(at("session-1.mcpr").exists() && at("session-3.mcpr").exists());
        assert!(at("mine.mcpr").exists() && !at("session-2.mcpr").exists());
        // Nothing goes while one of the clips cannot be read.
        std::fs::write(at("clip-2.json"), b"{").unwrap();
        sweep(folder.path(), None);
        assert!(at("session-3.mcpr").exists());
    }

    #[test]
    fn a_clip_names_a_recording_beside_it_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("clip.json");
        scene("session-1.mcpr").write(&file).unwrap();
        assert_eq!(Scene::read(&file).unwrap().to, 31_000);
        for wrong in ["../session-1.mcpr", "session-/../x.mcpr", "world.mcpr", "session-1"] {
            scene(wrong).write(&file).unwrap();
            assert!(Scene::read(&file).is_err(), "{wrong}");
        }
        let mut backwards = scene("session-1.mcpr");
        backwards.to = 0;
        backwards.write(&file).unwrap();
        assert!(Scene::read(&file).is_err());
    }

    #[test]
    fn a_clip_keeps_its_screen_until_it_is_closed() {
        assert!(!lost_screen("clip", Some("clip"), false));
        assert!(lost_screen("clip", None, false), "a recorded chest closed");
        assert!(lost_screen("clip", Some("menu"), false));
        assert!(!lost_screen("clip", None, true), "flying");
        assert!(!lost_screen("", None, false), "filmed without one");
    }

    #[test]
    fn the_free_camera_flies_where_it_looks() {
        let start = ControlCamera {
            position: Vec3::new(0.0, 64.0, 0.0),
            yaw: 0.0,
            pitch: 30.0,
            roll: None,
            fov: None,
        };
        // Yaw 0 looks south, towards greater z, and has east on its left.
        let ahead = flown(start, |key| key == KeyCode::KeyW, 1.0).position;
        assert!((ahead.z - PACE).abs() < 1e-9 && ahead.x.abs() < 1e-9 && ahead.y == 64.0);
        let left = flown(start, |key| key == KeyCode::KeyA, 1.0).position;
        assert!((left.x - PACE).abs() < 1e-9);
        let west = ControlCamera { yaw: 90.0, ..start };
        let ahead = flown(west, |key| key == KeyCode::KeyW, 1.0).position;
        assert!((ahead.x + PACE).abs() < 1e-9);
        let up = flown(start, |key| matches!(key, KeyCode::Space | KeyCode::ControlLeft), 1.0);
        assert!((up.position.y - 64.0 - 4.0 * PACE).abs() < 1e-9);
    }
}
