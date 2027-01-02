//! Sessions (`horizon_hooks::sessions`): more accounts in this process, each on a server it picks
//! from its own list. A session is a guest that shares neither P1's world nor its profile pages:
//! it starts with a copy of P1's settings, and they stay the same for all while shared
//! (`sessionsShared`). It ends at its title screen.
use super::*;
use horizon_client::{auth::AuthSession, title::Mode};
use horizon_hooks::{
    accounts::Account,
    sessions::{self, Ask, Now, Session, Show},
};

impl Split<'_> {
    pub(super) fn has_sessions(&self) -> bool {
        self.guests.iter().any(|g| g.session)
    }

    /// The guest keyboard and mouse drive, if it is a session.
    pub(super) fn session_played(&self) -> Option<usize> {
        let i = self.focus.checked_sub(1)?;
        self.guests.get(i).is_some_and(|g| g.session).then_some(i)
    }

    /// P1's controller, unless it plays a session now.
    pub(super) fn p1_pad(&self) -> Option<PadId> {
        let away = self.session_played().is_some();
        self.owners.pad_of(owners::P1).filter(|_| !away)
    }

    /// Whether player `i` is the one being played, or shares its screen: P1 and the players in
    /// its world are one group, each session is its own.
    fn played(&self, i: usize) -> bool {
        let own = |i: usize| i > 0 && self.guests.get(i - 1).is_some_and(|g| g.session);
        i == self.focus || !own(i) && !own(self.focus)
    }

    /// Whether player `i`'s view is on the screen.
    pub(super) fn seen(&self, i: usize) -> bool {
        self.show != Show::One || self.played(i)
    }

    /// Whether each view says whose it is.
    pub(super) fn sessions_named(&self) -> bool {
        self.show == Show::Split && self.has_sessions()
    }

    /// Unseen sessions draw nothing, and only the one being played is heard.
    pub(super) fn hide_sessions(&mut self) {
        for i in 0..self.players() {
            let (hidden, muted) = (!self.seen(i), !self.played(i));
            if let Some(game) = self.game_mut(i) {
                (game.session_hidden, game.audio.muted) = (hidden, muted);
            }
        }
    }

    /// P1 and the players on servers of their own.
    pub(super) fn session_players(&self) -> Vec<usize> {
        let own = |i: &usize| *i == 0 || self.guests[i - 1].session;
        (0..self.players()).filter(own).collect()
    }

    /// Settings one of them saved go to the others, unless they do not share them. Who turns that
    /// on or off does it for all; turned on, they get P1's.
    pub(super) fn share_settings(&mut self) {
        if !self.has_sessions() {
            self.shared = None;
            return;
        }
        let players = self.session_players();
        let wants = |split: &Self, i: usize| {
            let game = split.game(i);
            game.is_some_and(|g| g.settings.extras.sessions_shared)
        };
        let Some(shared) = self.shared else {
            self.shared = Some(wants(self, 0));
            self.note_saves();
            return;
        };
        if players.iter().any(|&i| wants(self, i) != shared) {
            self.shared = Some(!shared);
            for i in players {
                self.turn(i);
                if let Some(game) = self.game_mut(i) {
                    game.settings.extras.sessions_shared = !shared;
                    game.settings.save(&Game::options_path());
                }
            }
            self.turn(0);
            if !shared {
                self.give_settings(0);
            }
            self.note_saves();
        } else if shared {
            let saved = |&i: &usize| {
                let seat = self.seat_of(i) - 1;
                horizon_client::settings::saves(seat) != self.saves[seat]
            };
            // The one being played, if several did.
            let played = Some(self.focus).filter(|i| players.contains(i) && saved(i));
            if let Some(from) = played.or_else(|| players.iter().copied().find(saved)) {
                self.give_settings(from);
                self.note_saves();
            }
        }
    }

    /// Everybody's settings are as they should be now.
    fn note_saves(&mut self) {
        self.saves = std::array::from_fn(horizon_client::settings::saves);
    }

    /// Every other session's settings become those of player `from`.
    fn give_settings(&mut self, from: usize) {
        let Some(settings) = self.game(from).map(|g| g.settings.clone()) else {
            return;
        };
        for i in self.session_players() {
            if i == from {
                continue;
            }
            self.turn(i);
            let path = Game::options_path();
            let Some(game) = self.game(i) else { continue };
            let mut new = settings.clone();
            // What belongs to where it plays and how it was started stays its own.
            let server = game.settings.file.string("lastServer");
            new.file
                .set("lastServer", horizon_client::options_file::V::Str(server));
            new.fullbright_held = game.settings.fullbright_held;
            new.extras.agent_control = game.settings.extras.agent_control;
            // The crates' settings stores write the values of whoever's turn it is.
            self.turn(from);
            new.save(&path);
            self.turn(i);
            horizon_client::settings::Settings::load_stores(&path);
            if let Some(game) = self.game_mut(i) {
                game.settings = new;
                game.apply_settings();
            }
        }
        self.turn(0);
    }

    /// What was asked for since the last frame, and what there is to tell.
    pub(super) fn session_asks(&mut self) {
        for ask in sessions::engine::take() {
            match ask {
                Ask::Open(account) => {
                    let opened = self.open_session(account);
                    self.turn(0);
                    self.session_failed = opened.is_err();
                    if let Err(e) = opened {
                        log::warn!("Horizon: a session could not open: {e}");
                    }
                }
                Ask::Go(seat) => {
                    if let Some(i) = (0..self.players()).find(|&i| self.seat_of(i) == seat + 1) {
                        self.go(i);
                    }
                }
                Ask::Close(seat) => {
                    let found = |g: &Guest<'_>| g.session && g.seat == seat + 1;
                    if let Some(k) = self.guests.iter().position(found) {
                        self.remove_guest(k);
                    }
                }
                Ask::Show(show) => {
                    self.show = show;
                    for i in 1..self.players() {
                        self.place_session(i);
                    }
                }
            }
        }
        let all = (0..self.players()).filter_map(|i| {
            let game = self.game(i)?;
            let server = (game.remote.is_some() && game.integrated.is_none())
                .then(|| game.last_server.address())
                .flatten();
            (i == 0 || self.guests[i - 1].session).then(|| Session {
                seat: self.seat_of(i) - 1,
                name: game.options.player_name(),
                server: server.map(horizon_client::net::shown_address),
                played: i == self.focus,
            })
        });
        sessions::engine::publish(Now {
            all: all.collect(),
            show: self.show,
            failed: self.session_failed,
        });
    }

    /// The window player `i`, if a session, plays in.
    fn place_session(&mut self, i: usize) {
        if !self.guests[i - 1].session {
            return;
        }
        match self.show {
            Show::Windows if self.alone(i) => {}
            Show::Windows => self.choose(i, Spot::New),
            Show::One | Show::Split => self.set_window(i, 1),
        }
    }

    fn open_session(&mut self, account: Account) -> Result<()> {
        let seat = self.free_seat().ok_or("every seat is taken")?;
        if self.surfaces.is_empty() {
            self.enable()?;
        }
        self.turn(0);
        // Settings are saved to the options of whoever's turn it is: a copy, so P1's stay.
        let folder = Self::folder()?.join(format!(".session-{seat}"));
        if folder.exists() {
            std::fs::remove_dir_all(&folder)?;
        }
        std::fs::create_dir_all(&folder)?;
        let options = folder.join("options.txt");
        let settings = self.host.settings.clone();
        settings.save(&options);
        OPTIONS.set(Some(options.clone()));
        horizon_hooks::engine::set_seat(seat - 1);
        horizon_client::settings::Settings::load_stores(&options);
        let game = self
            .start_guest(seat, &options, settings)
            .and_then(|mut game| {
                game.options.own_session = true;
                game.options.player_name = Some(account.name.clone());
                game.split_auth = (account.token.as_deref())
                    .map(|token| Arc::new(AuthSession::new(&account.name, account.uuid, token)));
                let mut title = game
                    .new_title(std::env::current_dir()?.join("saves"))
                    .with_user(|| account.name.clone());
                title.last_server = game.settings.file.string("lastServer");
                title.skip_multiplayer_warning = true;
                title.open_multiplayer();
                game.show_title(title);
                Ok(game)
            });
        // What the game recorded while it started is its own.
        let widgets = widgets::take();
        OPTIONS.set(None);
        horizon_hooks::engine::set_seat(0);
        self.guests.push(Guest {
            game: game?,
            name: Some(account.name),
            seat,
            options,
            pad: None,
            window: 1,
            widgets,
            entered: false,
            bumpers: [false; 2],
            session: true,
        });
        self.note_saves();
        let i = self.guests.len();
        self.place_session(i);
        // The page it was asked for on is done with.
        if let Some((asker, _)) = self.player(self.focus)
            && asker.overlay_screen().is_some()
        {
            asker.close_overlay();
        }
        self.go(i);
        Ok(())
    }

    /// Whether session `k` is back at its title screen, or broke.
    pub(super) fn session_over(&self, k: usize) -> bool {
        let game = &self.guests[k].game;
        let title = game.title.as_ref();
        game.error.is_some() || title.is_some_and(|title| matches!(title.mode, Mode::Main))
    }

    /// Play as player `i`: keyboard, mouse and P1's controller go to it.
    fn go(&mut self, i: usize) {
        self.handoff(i);
        self.pad_effects();
        let surface = self.views().get(i).map_or(0, |v| v.0);
        let here = self.surfaces.iter().position(|s| s.focused);
        if here.is_some_and(|here| here != surface) {
            // It takes the pointer once its window has the focus.
            self.grab_next = true;
            self.surfaces[surface].window.focus_window();
        } else {
            self.grab(i);
        }
        let game = self.game(i);
        let server = game.and_then(|g| g.last_server.address().filter(|_| g.remote.is_some()));
        if let Some(server) = server.map(horizon_client::net::shown_address) {
            self.tag(i, &server);
        }
        self.turn(0);
    }

    /// The pointer goes to player `i` if it is in the world with no screen open.
    fn grab(&mut self, i: usize) {
        if let Some((game, _)) = self.player(i)
            && game.title.is_none()
            && game.player.is_some()
            && game.screen == crate::game::Screen::Playing
        {
            game.capture(true);
        }
    }

    /// Window `surface` got the focus: whoever plays in it gets keyboard and mouse.
    pub(super) fn session_window_focused(&mut self, surface: usize) {
        if !self.has_sessions() {
            return;
        }
        let views = self.views();
        if views.get(self.focus).is_none_or(|v| v.0 != surface)
            && let Some(i) = views.iter().position(|v| v.0 == surface)
        {
            self.handoff(i);
            self.pad_effects();
        }
        if std::mem::take(&mut self.grab_next) {
            self.grab(self.focus);
        }
    }

    /// The keys a crate above the engine named (`sessions::Keys`), before any session hears them.
    pub(super) fn session_key(&mut self, event: &WindowEvent) -> bool {
        use horizon_client::keybinds;
        let Some(keys) = sessions::engine::keys() else {
            return false;
        };
        let (input, types) = match event {
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                let winit::keyboard::PhysicalKey::Code(code) = event.physical_key else {
                    return false;
                };
                let text = event.text.as_ref();
                let types = text.is_some_and(|t| !t.chars().all(char::is_control));
                (keybinds::key_name(code).map(str::to_owned), types)
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => (Some(keybinds::mouse_name(*button)), true),
            _ => return false,
        };
        let Some(input) = input else { return false };
        let bound = |mapping: &str| self.host.settings.keys.get(mapping) == input;
        let (next, pointer) = (bound(keys.next), bound(keys.pointer));
        let Some(game) = self.game(self.focus) else {
            return false;
        };
        // A letter being typed, a click on a button, or the key being chosen in Controls.
        if !next && !pointer || types && !game.captured || game.options_waiting_for_key() {
            return false;
        }
        if next {
            if !self.has_sessions() {
                return false;
            }
            self.go((self.focus + 1) % self.players());
        } else {
            let free = game.captured;
            if free {
                if let Some((game, _)) = self.player(self.focus) {
                    game.capture(false);
                }
            } else {
                self.grab(self.focus);
            }
            self.turn(0);
        }
        true
    }
}
