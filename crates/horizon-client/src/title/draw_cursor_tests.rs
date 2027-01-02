use super::*;

#[test]
fn hovered_buttons_ask_for_the_hand_or_not_allowed() {
    use crate::widgets::Cursor;
    let mut f = Fixture::new();
    let atlas =
        crate::hud::HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
            (Path::new("/nonexistent/horizon-test-assets")).to_owned(),
        ))
        .unwrap();
    let cursor_over = |title: &Title, label: Option<&str>| {
        let mouse = label.map_or((0.0, 0.0), |label| {
            let buttons = title.buttons(480.0, 262.0);
            let b = buttons.iter().find(|b| b.label == label).unwrap();
            (b.x + b.w / 2.0, b.y + 10.0)
        });
        let _ = crate::widgets::take_cursor();
        title.draw(
            &atlas,
            &mut HudBatch::scratch([480, 262]),
            mouse,
            true,
            &mut |_, _| {},
        );
        crate::widgets::take_cursor()
    };
    assert_eq!(
        cursor_over(&f.title, Some("Singleplayer")),
        Cursor::PointingHand
    );
    assert_eq!(cursor_over(&f.title, None), Cursor::Arrow);
    // The world list's footer is inactive until a world is selected.
    f.world("A", "Alpha");
    f.title.enter_singleplayer();
    assert_eq!(cursor_over(&f.title, Some("Edit")), Cursor::NotAllowed);
}

/// A front draws focus as the pointer being there, so the button a click focused must not keep it
/// once the mouse has gone elsewhere. The keyboard's focus stays visible.
#[test]
fn a_clicked_button_is_lit_by_the_mouse_alone() {
    let size = (480.0, 262.0);
    let away = (0.0, 0.0);
    let mut f = Fixture::new();
    f.world("A", "Alpha");
    f.title.enter_singleplayer();
    let lit = |title: &Title, mouse| -> Vec<String> {
        let all = title.front_buttons(size.0, size.1, mouse);
        all.into_iter().filter(|b| b.hover).map(|b| b.label).collect()
    };
    let first = title_button(&f.title, size);
    f.title.focused_button = Some(first.0);
    assert_eq!(lit(&f.title, away).len(), 1, "focus of the keyboard shows");
    f.title.clicked_button = Some(first.0);
    assert!(lit(&f.title, away).is_empty(), "a click's does not");
    assert_eq!(lit(&f.title, first.1).len(), 1, "but the mouse over it does");
    f.title.tab_dir(false, size);
    assert_eq!(f.title.clicked_button, None);
    // Past the search field and the list, back to the same button.
    for _ in 0..12 {
        if f.title.focused_button == Some(first.0) {
            break;
        }
        f.title.tab_dir(false, size);
    }
    assert_eq!(f.title.focused_button, Some(first.0));
    assert_eq!(lit(&f.title, away).len(), 1, "until the keyboard moves it");
}

/// A button that can be pressed: its id and middle.
fn title_button(title: &Title, (w, h): (f32, f32)) -> (u8, (f32, f32)) {
    let buttons = title.buttons(w, h);
    let b = buttons.iter().find(|b| b.enabled).expect("a button");
    (b.id, (b.x + b.w / 2.0, b.y + b.h / 2.0))
}
