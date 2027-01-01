//! The Multiplayer server list over a running world, from a pause menu button
//! (`horizon_hooks::title::Opens::Servers`). It is the title's own list: a [`Title`] kept beside
//! the world and lent to `Game::title` only while one input event is handled, so that nothing
//! else takes the world for closed. Joining leaves the world as `horizon_hooks::servers` does.
use super::*;
use horizon_client::title::Mode;
use winit::event::WindowEvent;

impl Game<'_> {
    pub(in crate::game) fn open_world_servers(&mut self) {
        let saves = std::env::current_dir().unwrap_or_default().join("saves");
        let mut list = self.new_title(saves);
        list.last_server = self.settings.file.string("lastServer");
        list.skip_multiplayer_warning = true;
        list.open_multiplayer();
        self.set_screen(Screen::Servers);
        // A mod's `screen_opening` may have answered.
        if self.screen == Screen::Servers {
            self.pause_focus = None;
            self.world_servers = Some(list);
            self.capture(false);
        }
    }

    /// Whether `event` goes to the list: it stands as the title until
    /// [`Self::return_world_servers`].
    pub(in crate::game) fn lend_world_servers(&mut self, event: &WindowEvent) -> bool {
        let input = matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::Ime(_)
        );
        if !input || self.screen != Screen::Servers || self.title.is_some() {
            return false;
        }
        self.title = self.world_servers.take();
        self.world_servers_lent = self.title.is_some();
        if self.world_servers_lent {
            self.screen = Screen::Playing;
        }
        self.world_servers_lent
    }

    pub(in crate::game) fn return_world_servers(&mut self) {
        self.world_servers_lent = false;
        self.world_servers = self.title.take();
        // Something else opened over it, as the debug keys can.
        if self.screen != Screen::Playing {
            self.world_servers = None;
            return;
        }
        self.screen = Screen::Servers;
        let listed = |title: &Title| matches!(title.mode, Mode::Multiplayer(_));
        if !self.world_servers.as_ref().is_some_and(listed) {
            // Back or Escape in the list itself.
            self.world_servers = None;
            self.set_screen(Screen::Paused);
            self.capture(false);
        }
    }

    /// What the list asked for.
    pub(in crate::game) fn world_servers_action(&mut self, action: Action) {
        use horizon_client::clipboard::Clipboard;
        match action {
            Action::Connect {
                address,
                lan,
                server_name,
                ..
            } => {
                let name = server_name.as_deref().unwrap_or_default();
                horizon_hooks::servers::engine::go(name, &address, lan);
            }
            Action::CopyText(text) => self.clipboard.set(&text),
            // The list asks for nothing else.
            _ => {}
        }
    }

    pub(in crate::game) fn draw_world_servers(&mut self, batch: &mut HudBatch) {
        let Some(list) = self.world_servers.take() else {
            return;
        };
        let mut phase = |phase, batch: &mut HudBatch| self.draw_screen_phase(batch, phase);
        list.draw_with_items(
            &self.gui.atlas,
            Some(&self.pack.item_renderer),
            batch,
            self.cursor.pixel(),
            self.settings.file.bool("hideSplashTexts"),
            self.settings.file.bool("hideServerAddress"),
            &mut phase,
            None,
        );
        self.world_servers = Some(list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::DeviceId;

    /// The list over a world is the title's only while it is handed an event.
    #[test]
    fn a_list_over_the_world_is_the_title_for_its_own_input_only() {
        crate::game::native_entity_refs::tests::with_client_game(|game| {
            game.title = None;
            game.screen = Screen::Paused;
            game.open_world_servers();
            assert_eq!(game.screen, Screen::Servers);
            let listed = game.world_servers.as_ref().map(|list| list.front_screen());
            assert_eq!(listed, Some(Some("servers")));
            let event = WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: winit::event::MouseScrollDelta::LineDelta(0.0, 1.0),
                phase: winit::event::TouchPhase::Moved,
            };

            assert!(!game.lend_world_servers(&WindowEvent::RedrawRequested));
            assert!(game.lend_world_servers(&event));
            assert!(game.title.is_some() && game.screen == Screen::Playing);
            // Joining asks for the change; the world is left by the next frame.
            game.world_servers_action(Action::Connect {
                address: "play.example.com".to_owned(),
                lan: false,
                realm: false,
                server_name: Some("Example".to_owned()),
            });
            game.return_world_servers();
            assert!(game.title.is_none() && game.world_servers.is_some());
            assert_eq!(game.screen, Screen::Servers);
            let to = horizon_hooks::servers::engine::take().unwrap();
            assert_eq!((&*to.name, &*to.address), ("Example", "play.example.com"));

            // Escape in the list goes back to the pause menu.
            assert!(game.lend_world_servers(&event));
            game.title.as_mut().unwrap().escape();
            game.return_world_servers();
            assert_eq!(game.screen, Screen::Paused);
            assert!(game.title.is_none() && game.world_servers.is_none());
        });
    }
}
