//! The tab list's players, their profiles and skins.

use super::*;

use horizon_client::skins::{Download, Kind, OFFLINE_SKIN_LOCATION, Textures};
const OFFLINE_CAPE: &str = "capes/offline";

/// Connection-local results. Atlas residency and model overrides still run each frame.
#[derive(Default)]
pub(in crate::game) struct SkinCache {
    key: Option<(u128, bool, bool, u64, u64)>,
    pending: Vec<(u128, Textures)>,
    slim: std::collections::HashSet<u128>,
    capes: HashMap<u128, String>,
}

impl SkinCache {
    pub(in crate::game) fn invalidate(&mut self) {
        self.key = None;
    }
}

impl Remote {
    pub(super) fn resolve_skins(
        &mut self,
        replay: bool,
        evictions: u64,
        mut download: impl FnMut(Kind, &str) -> Download,
    ) {
        let local = self.profile;
        // The account fetch settles once. Never reuse an unsigned local skin
        // after a profile change, or the account's textures in a replay.
        let (changes, changed_to) = horizon_client::auth::changed_textures(local);
        let key = (
            local,
            replay,
            matches!(self.own_profile, OwnProfile::Done(Some(_))),
            evictions,
            changes,
        );
        let previous = if self.skin_cache.key != Some(key) {
            let mut pending: Vec<_> = skin_entries(
                &self.level_players,
                &self.skin_textures,
                &mut self.level_player_textures,
            )
            .into_iter()
            .map(|(id, stored)| (id, stored.clone()))
            .collect();
            // The account can supply a missing skin or just the equipped cape.
            if !replay && let OwnProfile::Done(Some(own)) = &self.own_profile {
                if let Some((_, textures)) = pending.iter_mut().find(|(id, _)| *id == local) {
                    fill_from_account(textures, own);
                } else if own.skin.is_some() || own.cape.is_some() {
                    pending.push((local, own.clone()));
                }
            }
            // What the player changed to since goes before what the server sent on joining.
            if !replay && let Some(own) = changed_to {
                pending.retain(|(id, _)| *id != local);
                pending.push((local, own));
            }
            self.skin_cache = SkinCache {
                key: Some(key),
                pending,
                ..Default::default()
            };
            Some(std::mem::take(&mut self.skins))
        } else {
            None
        };
        let cache = &mut self.skin_cache;
        let mut changed = false;
        cache.pending.retain(|(uuid, textures)| {
            let mut retry = false;
            let resolved = horizon_client::skins::lookup(textures, *uuid != local, |kind, url| {
                let state = download(kind, url);
                // Failed downloads have a retry deadline owned by the downloader.
                retry |= state != Download::Ready;
                state
            });
            if let Some(skin) = resolved {
                if let Some(skin) = skin {
                    cache.slim.remove(uuid);
                    if textures.slim {
                        cache.slim.insert(*uuid);
                    }
                    self.skins.insert(*uuid, skin);
                    changed = true;
                }
                if let Some(cape) = horizon_client::skins::cape(textures) {
                    cache.capes.insert(*uuid, cape);
                }
            }
            retry
        });
        if previous.is_some() && !replay && !horizon_client::skins::debug_default_skin_override() {
            if !self.skins.contains_key(&local)
                && let Some((_, slim)) = horizon_client::skins::offline_skin()
            {
                if *slim {
                    cache.slim.insert(local);
                }
                self.skins.insert(local, OFFLINE_SKIN_LOCATION.into());
            }
            if !cache.capes.contains_key(&local) && horizon_client::skins::offline_cape().is_some()
            {
                cache.capes.insert(local, OFFLINE_CAPE.into());
            }
        }
        if previous.is_some() || changed {
            self.skin_slim.clone_from(&cache.slim);
        }
        if previous.as_ref().map_or(changed, |old| old != &self.skins) {
            self.skins_revision = self.skins_revision.wrapping_add(1);
        }
    }
}

impl OwnProfile {
    pub(in crate::game) fn poll(
        &mut self,
        auth: Option<std::sync::Arc<horizon_client::auth::AuthSession>>,
    ) {
        match self {
            Self::Idle => {
                let Some(auth) = auth else {
                    *self = Self::Done(None);
                    return;
                };
                let (send, recv) = std::sync::mpsc::channel();
                std::thread::Builder::new()
                    .name("Own profile".into())
                    .spawn(move || {
                        let _ = send.send(horizon_client::auth::own_textures(auth.as_ref()));
                    })
                    .ok();
                *self = Self::Fetching(recv);
            }
            Self::Fetching(recv) => match recv.try_recv() {
                Ok(own) => *self = Self::Done(own),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => *self = Self::Done(None),
                Err(std::sync::mpsc::TryRecvError::Empty) => (),
            },
            Self::Done(_) => {}
        }
    }
}

/// The live tab list for the spectator menu (`PlayerInfo` by UUID), holding
/// only the fields the lookup reads so it can be passed alongside the menu
/// while the menu itself is mutably borrowed. A player no longer listed
/// resolves to `None`; the menu then stands by its frozen member values.
pub(in crate::game) struct SpectatorLive<'a> {
    remote: Option<&'a Remote>,
    downloads: &'a std::cell::RefCell<horizon_client::skins::Downloader>,
    slots: &'a horizon_client::skins::SkinSlots,
    atlas: &'a horizon_client::hud::HudAtlas,
}
impl horizon_client::spectator_menu::LivePlayers for SpectatorLive<'_> {
    fn live_player(&self, uuid: u128) -> Option<horizon_client::spectator_menu::LivePlayer> {
        let r = self.remote?;
        if !r.listed.contains(&uuid) {
            return None;
        }
        let enabled = r.tab_players.get(&uuid)?.game_mode != SPECTATOR;
        let skin = r
            .skins
            .get(&uuid)
            .cloned()
            .unwrap_or_else(|| horizon_client::tab_list::default_skin(uuid).to_owned());
        // `face_skin` for the tab list and spectator menu: the downloaded
        // skin once it is in the atlas, until then the profile's default.
        let skin = if (skin.starts_with("skins/") || skin == "horizon/offline_skin")
            && !skin_resident(self.downloads, self.slots, self.atlas, &skin)
        {
            horizon_client::tab_list::default_skin(uuid).to_owned()
        } else {
            skin
        };
        Some(horizon_client::spectator_menu::LivePlayer { skin, enabled })
    }
}

/// Whether a downloaded skin or cape is in the atlas to draw, marking it
/// drawn; if not (new, or its slot taken), its image is queued for upload
/// again and it is drawn from the next frame.
fn skin_resident(
    downloads: &std::cell::RefCell<horizon_client::skins::Downloader>,
    slots: &horizon_client::skins::SkinSlots,
    atlas: &horizon_client::hud::HudAtlas,
    location: &str,
) -> bool {
    let mut downloads = downloads.borrow_mut();
    if slots.contains(location) && atlas.sprites.contains_key(location) {
        downloads.drawn(location);
        true
    } else {
        downloads.again(location);
        false
    }
}

impl Game<'_> {
    /// The player list's view of the connection: the listed players (with
    /// their downloaded skins once ready), online mode, and which players
    /// are in the level with an upside-down name.
    pub(super) fn publish_tab_object_skins_body(&mut self) {
        let Some(r) = self.remote.as_mut() else {
            return;
        };
        let fingerprint = (
            r.listed.len(),
            r.listed.iter().fold(0, |xor, uuid| xor ^ uuid),
            r.skins_revision,
            self.gui.atlas.object_skins_revision,
        );
        if r.published_skins == Some(fingerprint) {
            return;
        }
        for uuid in &r.listed {
            let Some(p) = r.tab_players.get(uuid) else {
                continue;
            };
            let skin = r.skins.get(uuid).map_or_else(
                || horizon_client::tab_list::default_skin(*uuid),
                String::as_str,
            );
            for key in [
                format!("id:{uuid:032x}"),
                format!("name:{}", p.name.to_ascii_lowercase()),
            ] {
                if object_skin_changed(&self.gui.atlas.object_skins, &key, skin) {
                    self.gui.atlas.set_object_skin(key, skin.to_owned());
                }
            }
        }
        // Publication itself mutates the atlas; cache its final revision.
        r.published_skins = Some((
            fingerprint.0,
            fingerprint.1,
            fingerprint.2,
            self.gui.atlas.object_skins_revision,
        ));
    }
    pub(super) fn remote_tab_players_body(
        &mut self,
    ) -> Option<(Vec<horizon_client::tab_list::TabPlayer>, bool, Vec<u128>)> {
        self.update_remote_skins();
        self.publish_tab_object_skins();
        let mut players: Vec<_> = {
            let r = self.remote.as_ref()?;
            r.listed
                .iter()
                .filter_map(|u| r.tab_players.get(u).cloned())
                .collect()
        };
        for p in &mut players {
            p.skin = self
                .remote
                .as_ref()
                .and_then(|r| r.skins.get(&p.uuid).cloned())
                .unwrap_or_else(|| horizon_client::tab_list::default_skin(p.uuid).to_owned());
        }
        let r = self.remote.as_ref()?;
        let upside_down = players
            .iter()
            .filter(|p| {
                (p.name == "Dinnerbone" || p.name == "Grumm")
                    && (p.uuid == r.profile || r.level_players.values().any(|u| *u == p.uuid))
            })
            .map(|p| p.uuid)
            .collect();
        Some((players, r.online_mode, upside_down))
    }

    /// Resolve inline `object:player` profiles through the same skin cache as
    /// player heads on items. The next frame uses the uploaded atlas texture.
    pub(super) fn resolve_inline_profiles_body(
        &mut self,
        profiles: &[std::sync::Arc<serde_json::Value>],
    ) {
        use horizon_client::skins;
        for profile in profiles {
            let skin = skins::head_skin(
                profile,
                &mut self.skin_profiles.borrow_mut(),
                &mut self.skin_downloads.borrow_mut(),
                |location| self.gui.atlas.sprites.contains_key(location),
            );
            let id = skins::parse_profile(profile).id;
            let name = profile
                .as_str()
                .or_else(|| profile.get("name").and_then(serde_json::Value::as_str));
            // The player list's skin for the same profile is drawn too.
            let keys = [
                Some(format!("id:{id:032x}")),
                name.map(|n| format!("name:{}", n.to_ascii_lowercase())),
            ];
            for key in keys.iter().flatten() {
                if let Some(listed) = self.gui.atlas.object_skins.get(key)
                    && listed.starts_with("skins/")
                {
                    let listed = listed.clone();
                    self.again_skin(&listed);
                }
            }
            self.gui
                .atlas
                .set_object_skin(format!("id:{id:032x}"), skin.clone());
            if let Some(name) = name {
                self.gui
                    .atlas
                    .set_object_skin(format!("name:{}", name.to_ascii_lowercase()), skin);
            }
        }
    }
    pub(super) fn poll_own_profile_body(&mut self) {
        // A standalone replay shows the recording's textures: the viewing account's profile is
        // not fetched for it.
        let auth = if self.replay.standalone {
            None
        } else {
            self.auth()
        };
        let Some(r) = self.remote.as_mut() else {
            return;
        };
        r.own_profile.poll(auth);
    }
    /// `PlayerInfo.getSkin` for every player entity, including NPCs that are
    /// never in the tab list: resolve each profile's textures and give the
    /// level's player models their skin.
    /// The 3D skin layers model for a player (Options → Skin Customization,
    /// `threeDSkinLayers`): `kind`'s outer layer with one slab per painted
    /// texel, built once per (skin, slim) from the decoded image the skin
    /// downloader still holds (`horizon_client::mobs::skin_layers`). `None`
    /// while the option is off or the image is not in memory yet.
    pub(super) fn skin_3d_model_body(
        &self,
        kind: &std::sync::Arc<horizon_client::mobs::MobType>,
        skin: &str,
        slim: bool,
    ) -> Option<std::sync::Arc<horizon_client::mobs::Part>> {
        use horizon_client::mobs::skin_layers;
        if !self.settings.extras.three_d_skin_layers {
            return None;
        }
        let key = (skin.to_owned(), slim);
        if let Some(model) = self.skin_3d.borrow_mut().get(&key) {
            return Some(model);
        }
        let model_key = if slim { "player_slim#main" } else { "main" };
        let base = kind
            .layer(model_key)
            .cloned()
            .unwrap_or_else(|| kind.model.clone());
        // The game's own skins never went through the downloader: they are in the packs.
        let held = self.skin_downloads.borrow().image(skin).map(<[u8]>::to_vec);
        let image = held.or_else(|| self.skin_downloads.borrow().packed(skin))?;
        let model = std::sync::Arc::new(skin_layers::extrude(
            &base,
            &image,
            skin_layers::SIZE,
            skin_layers::DEPTH,
        )?);
        self.skin_3d.borrow_mut().insert(key, model.clone());
        Some(model)
    }

    pub(super) fn update_remote_skins_body(&mut self) {
        self.update_mannequin_skins();

        self.poll_own_profile();
        let Some(r) = self.remote.as_mut() else {
            return;
        };
        r.settle_skin_signatures();
        let mut downloads = self.skin_downloads.borrow_mut();
        r.resolve_skins(
            self.replay.standalone,
            downloads.ready_evictions(),
            |kind, url| downloads.state(kind, url),
        );
        drop(downloads);

        let offline_skin = r
            .skins
            .get(&r.profile)
            .is_some_and(|s| s == OFFLINE_SKIN_LOCATION);
        let offline_cape = r
            .skin_cache
            .capes
            .get(&r.profile)
            .is_some_and(|s| s == OFFLINE_CAPE);
        if offline_skin
            && (!self.skin_slots.contains(OFFLINE_SKIN_LOCATION)
                || !self.gui.atlas.sprites.contains_key(OFFLINE_SKIN_LOCATION))
            && let Some((rgba, _)) = horizon_client::skins::offline_skin()
        {
            self.store_skin(OFFLINE_SKIN_LOCATION.into(), rgba.clone());
        }
        if offline_cape
            && (!self.skin_slots.contains(OFFLINE_CAPE)
                || !self.gui.atlas.sprites.contains_key(OFFLINE_CAPE))
            && let Some(rgba) = horizon_client::skins::offline_cape()
        {
            self.store_skin(OFFLINE_CAPE.into(), rgba.to_vec());
        }
        let Some(r) = self.remote.as_ref() else {
            return;
        };
        let own = r.profile;
        let capes = &r.skin_cache.capes;
        let skin_of = |uuid: u128| match r.skins.get(&uuid) {
            Some(skin) => (skin.clone(), r.skin_cache.slim.contains(&uuid)),
            None => {
                let skin = horizon_client::tab_list::default_skin(uuid);
                (skin.to_owned(), skin.contains("/slim/"))
            }
        };
        // Only the skins drawn hold atlas slots: the level's players, not
        // every entry of a busy server's player list.
        // Build once: resolving each player must not scan every level entity.
        let players: HashMap<_, _> = self
            .mobs
            .iter()
            .enumerate()
            .filter(|(_, m)| &*m.kind.id == "minecraft:player")
            .map(|(i, m)| (m.id, i))
            .collect();
        for (&id, &uuid) in &r.level_players {
            let Some(&i) = players.get(&(id as u32)) else {
                continue;
            };
            let (skin, is_slim) = self.drawn_skin(uuid, skin_of(uuid));
            let kind = self.mobs[i].kind.clone();
            let skin_3d = self.skin_3d_model(&kind, &skin, is_slim);
            let cape = capes.get(&uuid).filter(|c| self.again_skin(c)).cloned();
            let mob = &mut self.mobs[i];
            mob.skin = Some(skin);
            mob.slim = is_slim;
            mob.skin_3d = skin_3d;
            mob.cape = cape;
        }
        if self.player_model.is_some() {
            let (skin, is_slim) = self.drawn_skin(own, skin_of(own));
            // Avatar.isModelPartShown(CAPE): the Skin Customization option.
            let cape = capes
                .get(&own)
                .filter(|_| self.settings.file.bool("modelPart_cape"))
                .filter(|c| self.again_skin(c))
                .cloned();
            let kind = self.player_model.as_ref().map(|m| m.kind.clone());
            let skin_3d = kind
                .as_ref()
                .and_then(|kind| self.skin_3d_model(kind, &skin, is_slim));
            if let Some(mob) = self.player_model.as_mut() {
                mob.skin = Some(skin);
                mob.slim = is_slim;
                mob.skin_3d = skin_3d;
                mob.cape = cape;
            }
            // The profile rewrite above clobbered any frame-local `resolve_player_skin`
            // override applied before the HUD; put it back (and refresh its saved profile
            // snapshot) so the previews drawn after this resolution and the world/hand
            // extraction that follow see the override, not the profile.
            self.reapply_local_player_skin_override();
        }
    }

    /// Resolves every mannequin's skin and arm model from `DATA_PROFILE`:
    /// `PlayerSkin.Patch` `body` (`texture`) and `slim` (`model`) overrides
    /// take precedence, falling back to `properties["textures"]` or a dynamic
    /// `name`/`id` lookup.
    pub(super) fn update_mannequin_skins(&mut self) {
        // `ClientMannequin` resolves through `PlayerSkinRenderCache` into
        // `SkinManager.get`, which has no require-secure filter: nobody asks
        // whether these textures are signed, so they are called unsigned
        // instead of checking each signature.
        use horizon_client::skins::Signature::Unsigned;
        let mut resolved: Vec<(usize, Option<String>, bool)> = Vec::new();
        for (i, m) in self.mobs.iter().enumerate() {
            if &*m.kind.id != "minecraft:mannequin" {
                continue;
            }
            let Some(profile) = m.profile.as_ref() else {
                continue;
            };
            if let Some(texture) = profile.body.as_deref()
                && let Some(sprite) = horizon_client::skins::patch_skin(
                    texture,
                    &mut self.skin_downloads.borrow_mut(),
                    |location| self.gui.atlas.sprites.contains_key(location),
                )
            {
                let slim = profile.slim.unwrap_or(false);
                resolved.push((i, Some(sprite), slim));
                continue;
            }
            let t = profile.properties.iter().find(|p| p.name == "textures");
            let textures = if let Some(t) = t {
                horizon_client::skins::unpack_known(&t.value, Unsigned)
            } else {
                // `ResolvableProfile.resolveProfile`: no `textures` and
                // only a name or an id resolves through the services.
                let key = match (&profile.name, profile.uuid) {
                    (Some(name), None) => Some(horizon_client::skins::NameOrId::Name(name.clone())),
                    (None, Some(id)) => Some(horizon_client::skins::NameOrId::Id(id)),
                    _ => None,
                };
                key.and_then(
                    |key| match self.skin_profiles.borrow_mut().state_for_game(&key) {
                        horizon_client::skins::Resolve::Done(Some(resolved_profile)) => {
                            resolved_profile
                                .packed_textures()
                                .map(|value| horizon_client::skins::unpack_known(value, Unsigned))
                        }
                        _ => None,
                    },
                )
                .unwrap_or_default()
            };
            let skin = {
                let mut downloads = self.skin_downloads.borrow_mut();
                // Insecure lookup (above); a resolved set naming no skin
                // leaves the mannequin at its default body.
                horizon_client::skins::lookup(&textures, false, |kind, url| {
                    downloads.state(kind, url)
                })
                .flatten()
            };
            let slim = profile.slim.unwrap_or(skin.is_some() && textures.slim);
            resolved.push((i, skin, slim));
        }
        for (i, skin, slim) in resolved {
            let skin = skin.filter(|s| !s.starts_with("skins/") || self.again_skin(s));
            // Resolution and atlas uploads do not insert or remove mobs.
            let mob = &mut self.mobs[i];
            mob.slim = slim;
            mob.skin = skin;
        }
    }
    /// Puts a downloaded skin in an atlas skin slot (`SkinSlots::place`),
    /// unless every slot holds a skin drawn in the last frame.
    pub(super) fn store_skin_body(&mut self, location: String, rgba: Vec<u8>) {
        // 3D skin layers reads the pixels back when it builds the slabs.
        self.skin_downloads
            .borrow_mut()
            .remember_image(&location, &rgba);
        let Some((slot, evicted)) = self.skin_slots.place(location.clone()) else {
            return;
        };
        if let Some(old) = evicted {
            self.gui.atlas.sprites.remove(&old);
        }
        let Some(mut rect) = self.gui.atlas.skin_slot(slot) else {
            return;
        };
        let (w, h) = (self.gui.atlas.width as f32, self.gui.atlas.height as f32);
        self.map_patches.push(horizon_client::font::Patch {
            x: (rect.u0 * w).round() as u32,
            y: (rect.v0 * h).round() as u32,
            width: 64,
            height: 64,
            rgba,
        });
        // A cape is a 64x32 texture in the top half of the slot (skins::process_cape).
        if location.starts_with("capes/") {
            rect.v1 = (rect.v0 + rect.v1) / 2.0;
        }
        self.gui.atlas.sprites.insert(location, rect);
    }
    /// Whether a downloaded skin or cape is in the atlas to draw, marking it
    /// drawn; if not (new, or its slot taken), its image is queued for upload
    /// again and it is drawn from the next frame.
    pub(super) fn again_skin_body(&self, location: &str) -> bool {
        // A slot without its sprite (the atlas was rebuilt, or the upload
        // never happened) counts as missing, so the skin is stored again.
        skin_resident(
            &self.skin_downloads,
            &self.skin_slots,
            &self.gui.atlas,
            location,
        )
    }
    /// The live tab-list lookup the spectator menu resolves its members
    /// through, from the caller's own field borrows so it can be passed
    /// while `spectator_gui` is borrowed mutably; see [`SpectatorLive`].
    pub(super) fn spectator_live_parts_body<'a>(
        remote: Option<&'a Remote>,
        downloads: &'a std::cell::RefCell<horizon_client::skins::Downloader>,
        slots: &'a horizon_client::skins::SkinSlots,
        atlas: &'a horizon_client::hud::HudAtlas,
    ) -> SpectatorLive<'a> {
        SpectatorLive {
            remote,
            downloads,
            slots,
            atlas,
        }
    }
    /// A player's skin and model as drawn: the downloaded skin once it is in
    /// the atlas, until then the profile's default (`DefaultPlayerSkin.get`),
    /// as `PlayerInfo.getSkin` gives before the texture has loaded.
    pub(super) fn drawn_skin_body(
        &self,
        uuid: u128,
        (skin, slim): (String, bool),
    ) -> (String, bool) {
        if (skin.starts_with("skins/") || skin == "horizon/offline_skin") && !self.again_skin(&skin)
        {
            let skin = horizon_client::tab_list::default_skin(uuid);
            return (skin.to_owned(), skin.contains("/slim/"));
        }
        (skin, slim)
    }
    /// `drawn_skin` for a face in the player list or spectator menu.
    pub(super) fn face_skin_body(&self, uuid: u128, skin: &str) -> String {
        self.drawn_skin(uuid, (skin.to_owned(), false)).0
    }
    /// Skin texture key for a `GuiDraw::PlayerFace` draw: a player with a
    /// `PlayerInfo` on the connection uses their player-list skin (falling back
    /// to their default until uploaded); any other UUID resolves through the
    /// non-blocking head skin cache (`skins::face_skin`), returning the UUID's
    /// default skin until the texture is in the atlas.
    pub(super) fn player_face_skin_body(&self, uuid: u128) -> String {
        if let Some(r) = self.remote.as_ref()
            && r.tab_players.contains_key(&uuid)
        {
            let skin = r.skins.get(&uuid).map_or_else(
                || horizon_client::tab_list::default_skin(uuid),
                String::as_str,
            );
            return self.face_skin(uuid, skin);
        }
        horizon_client::skins::face_skin(
            uuid,
            &mut self.skin_profiles.borrow_mut(),
            &mut self.skin_downloads.borrow_mut(),
            |location| self.gui.atlas.sprites.contains_key(location),
        )
    }
    /// ChatType.Bound.decorate (`Decoration::Chat`) and `decorateNarration`
    /// (`Decoration::Narration`): the chat type's decoration from the
    /// server's registry, applied to `content`.
    pub(super) fn decorate_chat_body(
        &self,
        bound: &play::ChatTypeBound,
        content: &serde_json::Value,
        decoration: Decoration,
    ) -> horizon_client::text::Text {
        use horizon_client::scoreboard::comp_text;
        let Some(r) = self.remote.as_ref() else {
            return comp_text(content);
        };
        let inline_tag;
        let chat_type = match &bound.chat_type {
            play::ChatTypeHolder::Registry(id) => r.registries.data("minecraft:chat_type", *id),
            play::ChatTypeHolder::Direct(inline) => {
                inline_tag = inline.to_tag();
                Some(&inline_tag)
            }
        };
        comp_text(&chat_type_decorate(chat_type, decoration, bound, content))
    }
}

/// `Minecraft.profileFuture`: where the server's textures for the local player name no skin
/// (single player sends none) or no cape, the signed-in account's own fill them in, the skin
/// with its model. What live rendering draws, and so what a recording keeps of the player.
pub(super) fn fill_from_account(
    textures: &mut horizon_client::skins::Textures,
    account: &horizon_client::skins::Textures,
) {
    if textures.skin.is_none() {
        textures.skin = account.skin.clone();
        if account.skin.is_some() {
            textures.slim = account.slim;
        }
    }
    if textures.cape.is_none() {
        textures.cape = account.cape.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::fill_from_account;
    use horizon_client::skins::Textures;

    #[test]
    #[ignore = "daily"]
    fn remote_skin_cache_retries_only_unsettled_profiles() {
        use crate::game::native_entity_refs::tests::with_client_game;
        use horizon_client::skins::{Download, Kind};
        use horizon_protocol::packets::play::{self, Clientbound as C};

        with_client_game(|game| {
            let (client, _server) = horizon_protocol::connection::Pipe::pair();
            game.connect_local(client, "skin-cache").unwrap();
            let r = game.remote.as_mut().unwrap();
            r.profile = 0;
            for uuid in 1..=256 {
                r.skin_textures.insert(
                    uuid,
                    super::StoredTextures {
                        textures: Textures {
                            skin: Some(format!("https://textures.minecraft.net/texture/{uuid}")),
                            signed: uuid != 1,
                            slim: uuid == 2,
                            cape: (uuid == 2)
                                .then(|| "https://textures.minecraft.net/texture/cape".into()),
                            ..Default::default()
                        },
                        property: None,
                        verified: true,
                    },
                );
            }
            let mut calls = 0;
            r.resolve_skins(false, 0, |kind, _| {
                calls += 1;
                if kind == Kind::Cape {
                    Download::Pending
                } else {
                    Download::Ready
                }
            });
            assert_eq!(calls, 257);
            assert_eq!(r.skins.len(), 254);
            assert!(!r.skins.contains_key(&1));
            assert!(!r.skins.contains_key(&2));
            let revision = r.skins_revision;
            r.resolve_skins(false, 0, |_, _| Download::Failed);
            assert_eq!(revision, r.skins_revision);
            r.resolve_skins(false, 0, |_, _| {
                calls += 1;
                Download::Ready
            });
            assert_eq!(calls, 259);
            assert!(r.skin_cache.slim.contains(&2));
            assert!(r.skin_cache.capes.contains_key(&2));
            assert_ne!(revision, r.skins_revision);
            for _ in 0..100 {
                r.resolve_skins(false, 0, |_, _| panic!("looked up a settled profile"));
            }
            // A ready texture lost from the downloader must be queried again.
            r.resolve_skins(false, 1, |_, _| Download::Pending);
            assert!(r.skins.is_empty());
            r.profile = 1;
            r.resolve_skins(false, 1, |_, _| Download::Ready);
            assert!(r.skins.contains_key(&1));
            r.profile = 0;
            r.resolve_skins(false, 1, |_, _| Download::Ready);
            assert!(!r.skins.contains_key(&1));
            game.handle_packet(C::PlayerInfoRemove(play::PlayerInfoRemove {
                uuids: vec![2],
            }))
            .unwrap();
            let r = game.remote.as_mut().unwrap();
            r.resolve_skins(false, 1, |_, _| Download::Ready);
            assert!(!r.skins.contains_key(&2));
            assert!(!r.skin_cache.slim.contains(&2));
            assert!(!r.skin_cache.capes.contains_key(&2));
        });
    }

    #[test]
    #[ignore = "daily"]
    fn a_skin_changed_while_playing_goes_before_the_servers() {
        use crate::game::native_entity_refs::tests::with_client_game;
        use horizon_client::skins::Download;
        const PLAYER: u128 = 0x5c1_4a6e;
        with_client_game(|game| {
            let (client, _server) = horizon_protocol::connection::Pipe::pair();
            game.connect_local(client, "changed-skin").unwrap();
            let r = game.remote.as_mut().unwrap();
            r.profile = PLAYER;
            let textures = |name: &str, slim| Textures {
                skin: Some(format!("https://textures.minecraft.net/texture/{name}")),
                slim,
                ..Default::default()
            };
            r.own_profile = super::OwnProfile::Done(Some(textures("a1", false)));
            r.resolve_skins(false, 0, |_, _| Download::Ready);
            let before = r.skins.get(&PLAYER).cloned().unwrap();
            horizon_client::auth::wear(PLAYER, textures("b2", true));
            r.resolve_skins(false, 0, |_, _| Download::Ready);
            assert_ne!(r.skins.get(&PLAYER), Some(&before));
            assert!(r.skin_slim.contains(&PLAYER));
            // What was recorded stays as it was.
            r.resolve_skins(true, 0, |_, _| Download::Ready);
            assert!(!r.skin_slim.contains(&PLAYER));
        });
    }

    #[test]
    #[ignore = "daily"]
    fn remote_skin_cache_tracks_account_replay_and_late_keys() {
        use crate::game::native_entity_refs::tests::with_client_game;
        use horizon_client::skins::Download;
        use horizon_server_files::profiles::ServicesKeySets;
        with_client_game(|game| {
            let (client, _server) = horizon_protocol::connection::Pipe::pair();
            game.connect_local(client, "skin-account").unwrap();
            let r = game.remote.as_mut().unwrap();
            r.profile = 0;
            let textures = Textures {
                skin: Some("https://textures.minecraft.net/texture/test".into()),
                ..Default::default()
            };
            r.skin_textures.insert(
                1,
                super::StoredTextures {
                    textures: textures.clone(),
                    property: Some(("invalid".into(), None)),
                    verified: false,
                },
            );
            r.resolve_skins(false, 0, |_, _| Download::Ready);
            assert!(!r.skins.contains_key(&1));
            *r.services_keys.lock().unwrap() = super::ServicesKeys::Ready(ServicesKeySets {
                profile_property: vec![],
                player_certificate: vec![],
            });
            r.settle_skin_signatures();
            assert!(r.skin_textures[&1].verified);
            assert!(r.skin_cache.key.is_none());
            r.resolve_skins(false, 0, |_, _| Download::Ready);
            assert!(!r.skins.contains_key(&1));
            r.own_profile = super::OwnProfile::Done(Some(textures));
            r.resolve_skins(false, 0, |_, _| Download::Ready);
            assert_eq!(r.skins[&0], horizon_client::skins::skin_location("test"));
            r.resolve_skins(true, 0, |_, _| Download::Ready);
            assert!(r.skins.is_empty());
        });
    }

    /// A worker checks signatures. Nobody is signed before it answers, and a
    /// player who came meanwhile is checked next.
    #[test]
    #[ignore = "daily"]
    fn signatures_are_checked_off_the_frame() {
        use crate::game::native_entity_refs::tests::with_client_game;
        use horizon_protocol::rsa::{RsaPrivateKey, SignatureHash};
        use horizon_server_files::profiles::ServicesKeySets;
        with_client_game(|game| {
            let (client, _server) = horizon_protocol::connection::Pipe::pair();
            game.connect_local(client, "signed-skins").unwrap();
            let r = game.remote.as_mut().unwrap();
            let key = RsaPrivateKey::generate(1024).unwrap();
            let signature = key.sign(SignatureHash::Sha1, b"real").unwrap();
            let signature = horizon_client::lan::base64(&signature);
            *r.services_keys.lock().unwrap() = super::ServicesKeys::Ready(ServicesKeySets {
                profile_property: vec![key.public.clone()],
                player_certificate: vec![],
            });
            let stored = |value: &str| super::StoredTextures {
                textures: Textures::default(),
                property: Some((value.into(), Some(signature.clone()))),
                verified: false,
            };
            r.skin_textures.insert(1, stored("real"));
            r.skin_textures.insert(2, stored("forged"));
            r.settle_skin_signatures();
            assert!(!r.skin_textures[&1].verified && !r.skin_textures[&1].textures.signed);
            r.skin_textures.insert(3, stored("real"));
            for _ in 0..500 {
                r.settle_skin_signatures();
                if r.skin_textures.values().all(|s| s.verified) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let signed = |id| {
                (
                    r.skin_textures[&id].verified,
                    r.skin_textures[&id].textures.signed,
                )
            };
            assert_eq!(
                [1, 2, 3].map(signed),
                [(true, true), (true, false), (true, true)]
            );
            assert!(r.skin_checks.is_none());
        });
    }

    #[test]
    fn the_account_fills_only_what_the_server_names_none_of() {
        let account = Textures {
            skin: Some("account-skin".into()),
            slim: false,
            cape: Some("account-cape".into()),
            ..Textures::default()
        };
        // A server skin keeps its model; only the missing cape comes from the account.
        let mut textures = Textures {
            skin: Some("server-skin".into()),
            slim: true,
            ..Textures::default()
        };
        fill_from_account(&mut textures, &account);
        assert_eq!(textures.skin.as_deref(), Some("server-skin"));
        assert!(textures.slim);
        assert_eq!(textures.cape.as_deref(), Some("account-cape"));

        // A server cape stays too; a missing skin takes the account's with its model.
        let mut textures = Textures {
            slim: true,
            cape: Some("server-cape".into()),
            ..Textures::default()
        };
        fill_from_account(&mut textures, &account);
        assert_eq!(textures.skin.as_deref(), Some("account-skin"));
        assert!(!textures.slim);
        assert_eq!(textures.cape.as_deref(), Some("server-cape"));
    }
}
