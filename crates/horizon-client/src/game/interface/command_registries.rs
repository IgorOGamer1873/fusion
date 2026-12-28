//! The command registries the game keeps in step with what the world's content and data
//! packs define, outside the one-time build in `chat.rs`.
use super::Game;
use horizon_client::lan::data::SyncData;
use std::sync::Arc;

impl Game<'_> {
    /// Active enchantment registry snapshot for command codecs and completions.
    /// Replace both ID views; keep the existing registry tags intact.
    pub(in crate::game) fn sync_enchantment_registries(&mut self) {
        let ids = self
            .active_enchantment_definitions()
            .list
            .iter()
            .map(|entry| entry.id.to_string())
            .collect();
        self.ui.registries.set_enchantment_ids(ids);
    }
    /// `/dialog show`'s registry: vanilla's dialogs and the world packs'
    /// (`RegistryDataLoader` loads them before `ServerFunctionLibrary` compiles
    /// the functions, so a function naming a pack's dialog compiles). Without
    /// this the argument knew only the exported vanilla list and every
    /// function showing a pack's dialog was refused.
    pub(in crate::game) fn sync_dialog_registry(&mut self) {
        if self.pack_files().kind("dialog").next().is_none() {
            return;
        }
        let Some(sync) = self.world_sync() else {
            return;
        };
        let Some(names) = sync.wire_names("minecraft:dialog") else {
            return;
        };
        let mut ids = names.to_vec();
        ids.sort();
        ids.dedup();
        self.ui
            .registries
            .by_registry
            .entry("minecraft:dialog".into())
            .or_default()
            .ids = ids;
    }
    /// The open world's synchronized registries as its server sends them (the
    /// LAN hub's, or the same lazy table a first connection would get), when
    /// this game is the world's server.
    pub(in crate::game) fn world_sync(&self) -> Option<Arc<SyncData>> {
        if !self.is_logical_server() {
            return None;
        }
        self.lan
            .as_ref()
            .map(|host| host.hub.lan.shared.sync())
            .or_else(|| {
                super::lan::sync::sync_data(
                    &self.options.resources,
                    &self.res.core.item_data,
                    &self.pack_files(),
                )
                .ok()
            })
    }
}
