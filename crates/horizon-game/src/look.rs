//! The platform's look, given to the engine's extension point at startup (docs/layers.md): the colours,
//! sizes and fonts of the menus vanilla doesn't have (`docs/design-system.md`). The window icon is
//! branding, so the official executable gives it ([`crate::set_icon_png`]).
use horizon_client::menu_style::{
    Fonts, MenuStyle, Motion, OverlayColours, SettingsColours, Sizes, Surfaces,
};
use horizon_theme as theme;

/// The switch for the menus' look: `vanilla` gives them none, so the settings pages, the HUD
/// kit's tab strip and the overlays draw in the engine's `NEUTRAL` look, the settings pages on
/// vanilla's own surfaces (`docs/ui-kit.md`, "Its look").
const STYLE_VAR: &str = "HORIZON_MENU_STYLE";

/// Give the engine Horizon's menu look; call it once, before the first window opens.
pub(crate) fn give_menus() {
    if std::env::var(STYLE_VAR).is_ok_and(|v| v.eq_ignore_ascii_case("vanilla")) {
        return;
    }
    let (mut blocks, dark) = (theme::BLOCKS_DARK, theme::DARK);
    // A skin's widgets are on the settings pages too, in its colours.
    let skin = horizon_client::ui::skin_accents();
    if let Some([face, accent]) = skin {
        (blocks.accent, blocks.face) = (accent, face);
    }
    horizon_client::menu_style::install(MenuStyle {
        settings: SettingsColours {
            page: blocks.page,
            ink: blocks.ink,
            ink_soft: blocks.ink_soft,
            muted: blocks.muted,
            outline: blocks.outline,
            accent: blocks.accent,
            face: blocks.face,
            // The face's hover, lighter than `face`: the settings screen's own shade.
            face_hover: skin.map_or(0x6a50e6, |[_, accent]| accent),
            success: blocks.success,
            warn: blocks.warn,
            danger: blocks.danger,
        },
        overlay: OverlayColours {
            page: dark.page,
            backdrop_muted: theme::BACKDROP_MUTED,
            ink: dark.ink,
            ink_soft: dark.ink_soft,
            rule: dark.rule,
            accent: dark.accent,
            on_accent: dark.on_accent,
            lit: theme::night::NIGHT.accent,
            lit_edge: theme::night::NIGHT.accent_hi,
        },
        sizes: Sizes {
            caption: theme::CAPTION.px,
            label: theme::LABEL.px,
            ui: theme::UI.px,
            body: theme::BODY.px,
            title: theme::TITLE.px,
            display: theme::DISPLAY.px,
            micro: theme::MICRO.px,
            radius: theme::RADIUS,
            radius_plate: theme::RADIUS_PLATE,
            control_large: theme::CONTROL_LARGE,
        },
        fonts: Some(Fonts {
            regular: theme::fonts::GEIST_REGULAR,
            medium: theme::fonts::GEIST_MEDIUM,
            semibold: theme::fonts::GEIST_SEMIBOLD,
            mono: theme::fonts::GEIST_MONO,
        }),
        surfaces: if skin.is_some() {
            Surfaces::Vanilla
        } else {
            Surfaces::Flat
        },
        motion: Motion {
            ms: theme::MOVE.ms,
            curve: theme::MOVE.curve,
        },
    });
}
