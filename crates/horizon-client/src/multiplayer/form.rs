//! The multiplayer screens that are no list, for a front that draws them
//! (`horizon_hooks::title::Front::form`).
use super::draw::{reason_text, retry_text};
use super::*;
use crate::clipboard::FieldId;

/// A text field of such a screen.
pub(crate) struct FormField {
    pub label: String,
    pub value: String,
    pub id: FieldId,
    pub focused: bool,
}

/// Everything a front shows of such a screen besides its buttons.
pub(crate) struct FrontForm {
    pub screen: &'static str,
    pub heading: String,
    pub fields: Vec<FormField>,
    /// The longest value a field takes.
    pub max: usize,
    /// A question, or why the connection ended.
    pub message: Option<Text>,
    /// A line below that.
    pub note: String,
}

impl Screen {
    pub(super) fn fields(&self) -> Vec<FormField> {
        let field = |key: &str, fallback: &str, value: &String, id, focused| FormField {
            label: crate::lang::get_or(key, fallback),
            value: value.clone(),
            id,
            focused,
        };
        const ADDRESS: (&str, &str) = ("manageServer.enterIp", "Server Address");
        match self {
            Self::Edit {
                name,
                address,
                focus,
                ..
            } => vec![
                field(
                    "manageServer.enterName",
                    "Server Name",
                    name,
                    SERVER_NAME,
                    *focus == 0,
                ),
                field(ADDRESS.0, ADDRESS.1, address, SERVER_ADDRESS, *focus == 1),
            ],
            Self::Direct { address } => {
                vec![field(ADDRESS.0, ADDRESS.1, address, SERVER_DIRECT, true)]
            }
            Self::Friend {
                code, relay, focus, ..
            } => vec![
                field(
                    "horizon.multiplayer.invite_code",
                    "Invite Code",
                    code,
                    FRIEND_CODE,
                    *focus == 0,
                ),
                field(
                    "horizon.multiplayer.relay",
                    "Relay (optional)",
                    relay,
                    FRIEND_RELAY,
                    *focus == 1,
                ),
            ],
            _ => Vec::new(),
        }
    }
    /// Where a front puts the fields; `None` while the engine draws this screen itself.
    pub(crate) fn front_fields(&self, (w, h): (f32, f32)) -> Option<Vec<[f32; 4]>> {
        let count = match self {
            Self::Edit { .. } | Self::Friend { .. } => 2,
            Self::Direct { .. } => 1,
            Self::ConfirmDelete { .. } | Self::Disconnected { .. } => 0,
            Self::List { .. } | Self::Page(_) | Self::ConfirmLink { .. } => return None,
        };
        let front = horizon_hooks::title::engine::front("servers")?;
        let mut areas = vec![[0.0; 4]; count];
        front
            .form(self.id(), &mut areas, (w.ceil(), h.ceil()))
            .then_some(areas)
    }
    /// This screen for the front that draws it.
    pub(crate) fn front_form(&self, size: (f32, f32)) -> Option<FrontForm> {
        self.front_fields(size)?;
        let get = crate::lang::get_or;
        let (mut message, mut note) = (None, String::new());
        let heading = match self {
            Self::Edit { index: None, .. } => get("manageServer.add.title", "Add Server"),
            Self::Edit { .. } => get("manageServer.edit.title", "Edit Server Info"),
            Self::Direct { .. } => get("selectServer.direct", "Direct Connection"),
            Self::Friend { .. } => get("horizon.multiplayer.join_friend", "Join a Friend"),
            Self::ConfirmDelete { name, .. } => {
                message = Some(format_translation(
                    &get(
                        "selectServer.deleteWarning",
                        "'%s' will be lost forever! (A long time!)",
                    ),
                    &[Text::literal(name.clone())],
                ));
                get(
                    "selectServer.deleteQuestion",
                    "Are you sure you want to remove this server?",
                )
            }
            Self::Disconnected {
                title,
                reason,
                retry,
                ..
            } => {
                message = Some(reason_text(reason).resolve_legacy());
                note = retry.as_ref().map(retry_text).unwrap_or_default();
                title.text()
            }
            Self::List { .. } | Self::Page(_) | Self::ConfirmLink { .. } => return None,
        };
        Some(FrontForm {
            screen: self.id(),
            heading,
            fields: self.fields(),
            max: self.max_length(),
            message,
            note,
        })
    }
}
