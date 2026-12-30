//! Finished scoreboard text, kept while what it is made of stays the same.
use super::{NumberFormat, Objective, Scoreboard, Team};
use crate::text::Text;
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

/// More names than any crowd shows at once.
const NAMES: usize = 1024;
/// Components with more parts are built each time.
const PARTS: u32 = 256;

struct Name {
    language: u64,
    prefix: Value,
    suffix: Value,
    color: Option<String>,
    member: Text,
    shown: Text,
}

thread_local! {
    static KEPT: RefCell<HashMap<u64, Name>> = RefCell::default();
}

/// Adds `value` to `hasher`. False when its text can change by itself (a key binding shows the key
/// bound now) or is too large to keep.
fn digest(value: &Value, hasher: &mut impl Hasher, left: &mut u32) -> bool {
    let Some(rest) = left.checked_sub(1) else {
        return false;
    };
    *left = rest;
    std::mem::discriminant(value).hash(hasher);
    match value {
        Value::Array(all) => {
            all.len().hash(hasher);
            all.iter().all(|value| digest(value, hasher, left))
        }
        Value::Object(all) => {
            all.len().hash(hasher);
            all.iter().all(|(key, value)| {
                key.hash(hasher);
                key != "keybind" && digest(value, hasher, left)
            })
        }
        plain => {
            plain.hash(hasher);
            true
        }
    }
}

fn team_digest(team: &Team, hasher: &mut impl Hasher, left: &mut u32) -> bool {
    team.color.hash(hasher);
    digest(&team.prefix, hasher, left) && digest(&team.suffix, hasher, left)
}

/// `build(team, member)`, or what it made of the same before.
pub fn team_name(team: &Team, member: Text, build: fn(&Team, Text) -> Text) -> Text {
    let language = crate::lang::generation();
    let mut hasher = DefaultHasher::new();
    language.hash(&mut hasher);
    if member.spans.len() > PARTS as usize || !team_digest(team, &mut hasher, &mut { PARTS }) {
        return build(team, member);
    }
    for span in &member.spans {
        span.text.hash(&mut hasher);
    }
    let key = hasher.finish();
    let known = KEPT.with_borrow(|kept| {
        let name = kept.get(&key)?;
        let same = name.language == language
            && name.color == team.color
            && name.prefix == team.prefix
            && name.suffix == team.suffix
            && name.member.identical(&member);
        same.then(|| name.shown.clone())
    });
    if let Some(shown) = known {
        return shown;
    }
    let shown = build(team, member.clone());
    let name = Name {
        language,
        prefix: team.prefix.clone(),
        suffix: team.suffix.clone(),
        color: team.color.clone(),
        member,
        shown: shown.clone(),
    };
    KEPT.with_borrow_mut(|kept| {
        if kept.len() >= NAMES {
            kept.clear();
        }
        kept.insert(key, name);
    });
    shown
}

impl Scoreboard {
    /// A number for all that the sidebar shows of `objective`: while it stays the same, so does
    /// the sidebar. `None` when the text can change by itself.
    pub fn sidebar_key(&self, objective: &Objective) -> Option<u64> {
        let mut hasher = DefaultHasher::new();
        crate::lang::generation().hash(&mut hasher);
        let text = |value: &Value, hasher: &mut _| digest(value, hasher, &mut { PARTS });
        let format = |format: &Option<NumberFormat>, hasher: &mut DefaultHasher| {
            format.as_ref().map(std::mem::discriminant).hash(hasher);
            match format {
                Some(NumberFormat::Fixed(value) | NumberFormat::Styled(value)) => {
                    text(value, hasher)
                }
                Some(NumberFormat::Blank) | None => true,
            }
        };
        let mut settled = text(&objective.display_name, &mut hasher)
            && format(&objective.number_format, &mut hasher);
        // In the order the scores are listed, which decides between equal ones.
        for owner in self.holder_order.iter() {
            let scores = self.scores.get(owner);
            let Some(score) = scores.and_then(|scores| scores.get(&objective.name)) else {
                continue;
            };
            (owner, score.value, score.display.is_some()).hash(&mut hasher);
            settled &= score
                .display
                .as_ref()
                .is_none_or(|name| text(name, &mut hasher));
            settled &= format(&score.number_format, &mut hasher);
            let team = self.players_team(owner);
            team.is_some().hash(&mut hasher);
            settled &= team.is_none_or(|team| team_digest(team, &mut hasher, &mut { PARTS }));
        }
        settled.then(|| hasher.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn team() -> Team {
        let mut team = Team::new("red");
        team.prefix = json!({"text": "[", "color": "gold", "extra": [{"text": "VIP"}]});
        team.suffix = json!("]");
        team
    }

    #[test]
    fn a_kept_name_is_the_built_one_and_follows_every_change() {
        let mut team = team();
        let check = |team: &Team, member: &Text| {
            for _ in 0..2 {
                let shown = team.formatted_name(member.clone());
                assert!(shown.identical(&team.build_formatted_name(member.clone())));
            }
        };
        let member = Text::untrusted("Someone");
        check(&team, &member);
        // The same letters from another source are another text.
        check(&team, &Text::literal("Someone"));
        team.color = Some("red".into());
        check(&team, &member);
        team.suffix = json!({"text": "]", "bold": true});
        check(&team, &member);
        team.prefix = json!({"keybind": "key.jump"});
        check(&team, &member);
    }

    #[test]
    fn the_sidebar_key_follows_what_the_sidebar_shows() {
        let mut board = Scoreboard::default();
        board.objectives.push(objective());
        let key = |board: &Scoreboard| board.sidebar_key(&objective());
        let empty = key(&board);
        board.score_mut("a", "side").value = 3;
        let one = key(&board);
        assert_ne!(empty, one);
        assert_eq!(one, key(&board));
        board.score_mut("a", "side").value = 4;
        assert_ne!(one, key(&board));
        let mut bound = objective();
        bound.display_name = json!({"text": "", "extra": [{"keybind": "key.jump"}]});
        assert_eq!(board.sidebar_key(&bound), None);
    }

    fn objective() -> Objective {
        Objective {
            name: "side".into(),
            criteria: "dummy".into(),
            display_name: json!("Side"),
            render_type: super::super::RenderType::Integer,
            display_auto_update: false,
            number_format: None,
        }
    }
}
