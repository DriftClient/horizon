//! A splitscreen player dropped while connected logs out as any other connection does: a mod
//! hears `client_player_logging_out` for it, on that player's seat. Prepared resources only.
use super::super::{Guest, Split};
use crate::game::{
    Audio, Game, Options, Progress, Screen, Settings, execution_role::ExecutionRole,
    load_resources, native_entity_refs::tests::run_fresh_cases,
};
use mod_api::{ClientHost, ClientPlayerLoggingOutEvent, Hooks, ModEntry};
use std::sync::{Arc, Mutex};

/// The splitscreen seat that was active at each logout heard.
type Heard = Arc<Mutex<Vec<usize>>>;

struct Probe(Heard);

#[mod_api::__subscriptions]
impl Hooks for Probe {
    fn client_player_logging_out(
        &self,
        _: &mut dyn ClientHost,
        _: &mut ClientPlayerLoggingOutEvent,
    ) {
        self.0.lock().unwrap().push(horizon_hooks::seat());
    }
}

/// A game on a server's connection, out of the title screen.
fn connected(name: &str) -> Game<'static> {
    let root = std::path::PathBuf::from(std::env::var_os("HORIZON_TEST_RESOURCES").unwrap());
    let settings = Settings::default();
    let loaded = load_resources(
        horizon_assets::resource_source::ResourceRoot::directory(root.clone()),
        Vec::new(),
        None,
        &root,
        &settings,
        std::time::Instant::now(),
        false,
        ExecutionRole::IntegratedServer,
        &Progress::new(),
        &mut |_, _| unreachable!(),
    )
    .unwrap();
    let mut options = Options::parse(std::iter::empty()).unwrap().unwrap();
    options.resources = root.clone();
    options.execution_role = ExecutionRole::Client;
    let res = Box::leak(Box::new(loaded.resources));
    let mut game = Game::new(
        res,
        loaded.pack,
        loaded.gui.unwrap(),
        options,
        settings,
        Audio::silent(&horizon_assets::resource_source::ResourceSource::directory(
            root,
        )),
        None,
    )
    .unwrap();
    let (client, server) = horizon_protocol::connection::Pipe::pair();
    // The far end stays open: the connection is live while the game is.
    std::mem::forget(server);
    game.connect_local(client, name).unwrap();
    game.title = None;
    game.screen = Screen::Playing;
    game
}

fn guest(seat: usize, name: &str) -> Guest<'static> {
    Guest {
        game: Box::new(connected(name)),
        name: Some(name.to_owned()),
        seat,
        options: std::env::current_dir().unwrap().join(name),
        pad: None,
        window: 1,
        widgets: Default::default(),
        entered: false,
        bumpers: [false; 2],
        session: false,
    }
}

/// A split with a mod noting the logouts it hears, in a fresh process.
fn with_split(case: &str, test: impl FnOnce(&mut Split<'static>, &dyn Fn() -> Vec<usize>)) {
    if run_fresh_cases(
        &format!("game::split::players::logout_tests::{case}"),
        "HORIZON_SPLIT_LOGOUT_CASE",
        &["1"],
    ) {
        return;
    }
    let heard = Heard::default();
    let mods = vec![ModEntry::new(
        "split-logout",
        Box::new(Probe(heard.clone())),
    )];
    mod_platform::testing::with_mods(mods.into(), || {
        test(&mut Split::new(connected("P1")), &|| {
            heard.lock().unwrap().clone()
        });
    });
}

#[test]
#[ignore = "daily"]
fn a_connected_guest_logs_out_when_p1_leaves() {
    with_split(
        "a_connected_guest_logs_out_when_p1_leaves",
        |split, heard| {
            split.guests.push(guest(2, "P2"));
            split.host.leave_server(None).unwrap();
            assert_eq!(heard(), [0], "P1's own logout, on its seat");
            assert!(split.drop_out());
            assert!(split.guests.is_empty());
            assert_eq!(heard(), [0, 1], "the player P1 took along, on its seat");
            assert_eq!(horizon_hooks::seat(), 0, "P1's seat again");
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_connected_guest_logs_out_when_its_game_fails() {
    with_split(
        "a_connected_guest_logs_out_when_its_game_fails",
        |split, heard| {
            // P1 is still on its server.
            let mut failed = guest(2, "P2");
            failed.game.error = Some("stopped".into());
            split.guests.push(failed);
            assert!(split.drop_out());
            assert!(split.guests.is_empty());
            assert_eq!(heard(), [1], "a failed player's game, on its seat");
            assert_eq!(horizon_hooks::seat(), 0, "P1's seat again");
        },
    );
}

/// A session is on a server of its own, unlike the players P1 takes along.
#[test]
#[ignore = "daily"]
fn a_session_plays_on_when_p1_leaves_and_is_drawn_while_played() {
    with_split(
        "a_session_plays_on_when_p1_leaves_and_is_drawn_while_played",
        |split, heard| {
            let mut session = guest(2, "Alice");
            session.session = true;
            split.guests.push(session);
            split.host.leave_server(None).unwrap();
            split.drop_out();
            assert_eq!(split.guests.len(), 1);
            assert_eq!(heard(), [0], "P1's own logout alone");
            for played in [0, 1] {
                split.focus = played;
                assert_eq!([split.seen(0), split.seen(1)], [played == 0, played == 1]);
            }
            split.show = horizon_hooks::sessions::Show::Split;
            assert!(split.seen(0) && split.seen(1));
        },
    );
}

/// What one session saves is everybody's, until they stop sharing.
#[test]
#[ignore = "daily"]
fn sessions_share_settings_until_told_not_to() {
    with_split("sessions_share_settings_until_told_not_to", |split, _| {
        let folder = tempfile::tempdir().unwrap();
        horizon_client::logging::set_player_dir(folder.path().join("P1"));
        let mut session = guest(2, "Alice");
        session.session = true;
        session.options = folder.path().join("Alice/options.txt");
        std::fs::create_dir_all(session.options.parent().unwrap()).unwrap();
        split.guests.push(session);
        let change = |split: &mut Split<'static>, i: usize, fov: f32, server: &str| {
            split.turn(i);
            let game = split.game_mut(i).unwrap();
            game.settings.fov = fov;
            let server = horizon_client::options_file::V::Str(server.into());
            game.settings.file.set("lastServer", server);
            game.settings.save(&Game::options_path());
            split.turn(0);
            split.share_settings();
        };
        let fov = |split: &Split<'_>| [0, 1].map(|i| split.game(i).unwrap().settings.fov);
        split.share_settings();
        change(split, 1, 90.0, "one");
        assert_eq!(fov(split), [90.0, 90.0], "from a session to P1");
        change(split, 0, 80.0, "two");
        assert_eq!(fov(split), [80.0, 80.0], "from P1 to a session");
        let server = split.game(1).unwrap().settings.file.string("lastServer");
        assert_eq!(server, "one", "each keeps its own server");
        let saved = horizon_client::settings::Settings::load(&folder.path().join("P1/options.txt"));
        assert_eq!(saved.fov, 80.0);

        split.guests[0].game.settings.extras.sessions_shared = false;
        split.share_settings();
        assert!(!split.host.settings.extras.sessions_shared, "off for all");
        change(split, 1, 100.0, "one");
        assert_eq!(fov(split), [80.0, 100.0], "each has its own");

        split.guests[0].game.settings.extras.sessions_shared = true;
        split.share_settings();
        assert_eq!(fov(split), [80.0, 80.0], "P1's when they share again");
    });
}
