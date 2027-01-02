//! Registered overlay screens (`horizon_hooks::screens`): drawn over the
//! world, not pausing, or over the title when one of its buttons opens it. The
//! engine opens, closes and draws whichever screen is registered under the
//! current `Screen::Overlay` id and forwards its
//! trigger key, digits, Escape, clicks and trigger release to it; what the
//! screen offers and does is the registering crate's.

use super::*;

use horizon_client::clipboard::EditShortcut;
use horizon_client::hud::{HudAtlas, HudBatch, pictures::Picture, rgba};
use horizon_hooks::screens::{Canvas, Edit, Entry, Host, Key, OverlayScreen, Pointer};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::keyboard::PhysicalKey;

impl Game<'_> {
    pub(in crate::game) fn overlay_screen(&self) -> Option<&'static dyn OverlayScreen> {
        match self.screen {
            Screen::Overlay(id) => horizon_hooks::screens::engine::find(id),
            _ => None,
        }
    }

    pub(in crate::game) fn open_overlay_screen(&mut self, screen: &'static dyn OverlayScreen) {
        self.set_screen(Screen::Overlay(screen.id()));
        if self.screen != Screen::Overlay(screen.id()) {
            // A mod's `screen_opening` answered.
            return;
        }
        self.native_input.mappings.release_all();
        self.keys.clear();
        self.left = false;
        self.right = false;
        self.mining = None;
        self.capture(false);
        // Last, so a close or choose asked from `opened` stands.
        screen.opened(self);
    }

    pub(in crate::game) fn close_overlay(&mut self) {
        let overlay = self.overlay_screen();
        self.set_screen(Screen::Playing);
        if matches!(self.screen, Screen::Overlay(_)) {
            // A mod's `screen_opening` kept the overlay.
            return;
        }
        if let Some(overlay) = overlay {
            self.clip_screen_closed(overlay.id());
            overlay.closed();
        }
        if self.screen == Screen::Playing {
            self.capture(true);
        }
    }

    /// The screen was already replaced (a server-driven close): deliver
    /// `closed` to the dismissed screen itself, not the current one.
    pub(in crate::game) fn overlay_dismissed(&mut self, id: &'static str) {
        if let Some(screen) = horizon_hooks::screens::engine::find(id) {
            screen.closed();
        }
        self.overlay_image = None;
        self.overlay_pictures.clear();
        self.audio.resume();
        // Over the title the pointer stays free.
        self.capture(self.title.is_none());
    }

    fn trigger_key(&self, screen: &'static dyn OverlayScreen) -> Option<KeyCode> {
        screen
            .trigger()
            .and_then(|m| horizon_client::keybinds::key_code(self.settings.keys.get(m)))
    }

    pub(in crate::game) fn overlay_key(&mut self, key: KeyCode) -> bool {
        if self.screen == Screen::Playing {
            for screen in horizon_hooks::screens::engine::all().iter().copied() {
                if screen.enabled() && self.trigger_key(screen) == Some(key) {
                    self.open_overlay_screen(screen);
                    return true;
                }
            }
            return false;
        }
        let Some(screen) = self.overlay_screen() else {
            return false;
        };
        if !screen.typing() && self.trigger_key(screen) == Some(key) {
            screen.key(Key::Trigger, self);
            return true;
        }
        let slot = match key {
            KeyCode::Digit1
            | KeyCode::Digit2
            | KeyCode::Digit3
            | KeyCode::Digit4
            | KeyCode::Digit5
            | KeyCode::Digit6
            | KeyCode::Digit7
            | KeyCode::Digit8 => (key as u32).wrapping_sub(KeyCode::Digit1 as u32) as usize,
            _ => return false,
        };
        screen.key(Key::Digit(slot as u8), self);
        true
    }

    pub(in crate::game) fn overlay_escape(&mut self) {
        if let Some(screen) = self.overlay_screen() {
            screen.key(Key::Escape, self);
        }
    }

    pub(in crate::game) fn overlay_event(&mut self, event: &WindowEvent) -> bool {
        let Some(screen) = self.overlay_screen() else {
            return false;
        };
        match event {
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Released => {
                if let PhysicalKey::Code(k) = event.physical_key
                    && self.settings.keys.translate(k) == self.trigger_key(screen).map(Ok)
                {
                    screen.trigger_released(self);
                    return true;
                }
                false
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(back) = self.undo_shortcut(event) {
                    let edit = if back { Edit::Undo } else { Edit::Redo };
                    if screen.edit(edit).is_some() {
                        return true;
                    }
                }
                if let Some(shortcut) = self.edit_shortcut(event) {
                    let edit = match shortcut {
                        EditShortcut::SelectAll => Edit::SelectAll,
                        EditShortcut::Copy => Edit::Copy,
                        EditShortcut::Cut => Edit::Cut,
                        EditShortcut::Paste => Edit::Paste,
                    };
                    if let Some(text) = screen.edit(edit) {
                        if edit == Edit::Paste {
                            let text = self.clipboard.text();
                            screen.typed(&text, self);
                        } else {
                            self.clipboard.set_text(&text);
                        }
                        return true;
                    }
                }
                if let PhysicalKey::Code(key) = event.physical_key
                    && let Some(name) = horizon_client::keybinds::key_name(key)
                    && screen.pressed(name)
                {
                    return true;
                }
                if event.physical_key == PhysicalKey::Code(KeyCode::Backspace) {
                    screen.key(Key::Backspace, self);
                    return true;
                }
                if matches!(
                    event.physical_key,
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter)
                ) {
                    screen.key(Key::Enter, self);
                    return true;
                }
                match event.text.as_deref() {
                    Some(text) if !text.is_empty() && !text.contains(char::is_control) => {
                        screen.typed(text, self)
                    }
                    _ => false,
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pointer = match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => Pointer::LeftDown,
                    (MouseButton::Left, ElementState::Released) => Pointer::LeftUp,
                    (MouseButton::Right, ElementState::Pressed) => Pointer::RightDown,
                    _ => return false,
                };
                screen.pointer(pointer, self.cursor.input(), self);
                pointer == Pointer::LeftDown
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => *y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                screen.pointer(Pointer::Wheel(notches), self.cursor.input(), self);
                true
            }
            _ => false,
        }
    }

    pub(in crate::game) fn overlay_control_name(&self) -> Option<&'static str> {
        self.overlay_screen().map(|s| s.control_name())
    }

    pub(in crate::game) fn draw_overlay(&mut self, batch: &mut HudBatch) {
        let Some(screen) = self.overlay_screen() else {
            return;
        };
        horizon_client::widgets::begin_screen(|| {
            horizon_client::widgets::ScreenInfo::new(screen.id(), screen.title())
        });
        let entries = horizon_hooks::screens::Host::entries(self);
        let mut host = DrawHost {
            entries,
            pending: None,
            refresh_requested: false,
        };
        let cursor = self.cursor.input();
        let image = self.overlay_image.take();
        let pictures = std::mem::take(&mut self.overlay_pictures);
        let mut canvas = OverlayCanvas {
            game: self,
            batch,
            atlas: &self.gui.atlas,
            cursor,
            image,
            pictures,
        };
        screen.draw(&mut canvas, &mut host);
        (self.overlay_image, self.overlay_pictures) = (canvas.image, canvas.pictures);
        if host.refresh_requested && host.pending.is_none() {
            horizon_hooks::screens::Host::refresh(self);
        }
        match host.pending {
            Some(None) => horizon_hooks::screens::Host::close(self),
            Some(Some(id)) => horizon_hooks::screens::Host::choose(self, &id),
            None => {}
        }
    }
}

struct DrawHost {
    entries: Vec<Entry>,
    pending: Option<Option<String>>,
    refresh_requested: bool,
}

impl Host for DrawHost {
    fn entries(&mut self) -> Vec<Entry> {
        self.entries.clone()
    }

    fn close(&mut self) {
        self.pending = Some(None);
    }

    fn choose(&mut self, id: &str) {
        self.pending = Some(Some(id.to_string()));
    }

    fn refresh(&mut self) {
        self.refresh_requested = true;
    }
}

struct OverlayCanvas<'g, 'a> {
    game: &'a Game<'g>,
    batch: &'a mut HudBatch,
    atlas: &'a HudAtlas,
    cursor: (f32, f32),
    image: Option<std::sync::Arc<Picture>>,
    pictures: std::collections::HashMap<u32, std::sync::Arc<Picture>>,
}

/// `0xAARRGGBB`, as the screens give it, in the batch's order.
fn colour(argb: u32) -> u32 {
    let [a, r, g, b] = argb.to_be_bytes();
    rgba(r, g, b, a)
}

impl Canvas for OverlayCanvas<'_, '_> {
    fn size(&self) -> (f32, f32) {
        (self.batch.width, self.batch.height)
    }

    fn cursor(&self) -> (f32, f32) {
        self.cursor
    }

    fn quad(&mut self, points: [[f32; 2]; 4], argb: u32) {
        self.batch.fill_quad(self.atlas, points, colour(argb));
    }

    fn text(&mut self, x: f32, y: f32, text: &str, argb: u32, shadow: bool) {
        self.batch
            .text(self.atlas, text, x, y, colour(argb), shadow);
    }

    fn text_key(&mut self, x: f32, y: f32, key: &str, argb: u32, shadow: bool) {
        self.batch.text_styled(
            self.atlas,
            &horizon_client::text::Text::translate(key, &[]),
            x,
            y,
            colour(argb),
            shadow,
        );
    }

    fn text_width(&self, text: &str) -> f32 {
        HudBatch::text_width(self.atlas, text)
    }

    fn key_text(&self, key: &str) -> String {
        horizon_client::text::Text::translate(key, &[]).plain()
    }

    fn key_width(&self, key: &str) -> f32 {
        HudBatch::text_width(self.atlas, &self.key_text(key))
    }

    fn scale(&self) -> f32 {
        self.batch.scale
    }

    fn set_image(&mut self, width: u32, height: u32, rgba: &[u8]) {
        if let Some(image) = Picture::from_rgba(width, height, rgba.to_vec()) {
            self.image = Some(image);
        }
    }
    fn share_image(&mut self, sheet: &horizon_hooks::pictures::Sheet<'_>) {
        if let Some(image) = Picture::shared(sheet) {
            self.image = Some(image);
        }
    }

    fn textured(&mut self, points: [[f32; 2]; 4], uv: [[f32; 2]; 4], argb: u32) {
        if let Some(image) = &self.image {
            self.batch.picture_quad(image, points, uv, colour(argb));
        }
    }

    fn pane(&mut self, pane: &horizon_hooks::shaders::Pane) {
        self.batch.pane(pane);
    }

    fn keep_picture(&mut self, id: u32, width: u32, height: u32, pixels: &[u8]) {
        if let Some(image) = Picture::from_rgba(width, height, pixels.to_vec()) {
            self.pictures.insert(id, image);
        }
    }
    fn drop_picture(&mut self, id: u32) {
        self.pictures.remove(&id);
    }
    fn picture(&mut self, id: u32, points: [[f32; 2]; 4], uv: [[f32; 2]; 4], argb: u32) -> bool {
        let Some(image) = self.pictures.get(&id) else {
            return false;
        };
        self.batch.picture_quad(image, points, uv, colour(argb));
        true
    }

    fn item(&mut self, id: &str, x: f32, y: f32, size: f32) {
        if self.game.items().get(id).is_none() {
            return;
        }
        let start = self.batch.vertices.len();
        let stack = horizon_client::items::ItemStack::new(id, 1);
        self.game.draw_item_model(self.batch, &stack, x, y);
        self.batch
            .scale_since(start, x, y, size / 16.0, size / 16.0);
    }

    fn background(&mut self) {
        self.game.draw_screen_phase(
            self.batch,
            horizon_client::screen_draw::RenderPhase::Background,
        );
    }

    fn foreground(&mut self) {
        self.game.draw_screen_phase(
            self.batch,
            horizon_client::screen_draw::RenderPhase::Foreground,
        );
    }
}
