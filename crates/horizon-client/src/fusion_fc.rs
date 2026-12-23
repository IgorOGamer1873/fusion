//! FC (Fusion Compatibility): just enough of Fabric API's registry sync for Fusion to join a Fabric
//! server that runs FC Bridge.
//!
//! A Fabric server with mod blocks or items disconnects every client that cannot take its
//! `fabric:registry/sync` payload. During configuration it sends `minecraft:register` (its
//! channels) and then a ping; a client that answers with its own `minecraft:register` before the
//! pong is taken as able to receive those channels. The server then sends the registry ids and
//! waits for `fabric:registry/sync/complete`.
//!
//! Fusion does not remap ids: FC Bridge, on the server, puts the mods' blocks and items in the
//! order a Fusion content mod gets (after vanilla, blocks by namespace and path, items by id), and
//! Igor's Box makes the content mods from what the bridge exports. So Fusion only checks that the
//! server's mod entries are the ones it has, in the same places, and answers.
//!
//! Only on when the launcher asks for it (`FUSION_FC=1`): a vanilla or Horizon server never sees
//! any of this.

pub const REGISTER: &str = "minecraft:register";
pub const SYNC: &str = "fabric:registry/sync";
pub const SYNC_COMPLETE: &str = "fabric:registry/sync/complete";
/// Fabric API's mod protocols: the server lists the protocol of each mod that declares one
/// (`fabric:mod_protocol_v1`) and refuses a client that cannot answer which it speaks.
pub const MOD_PROTOCOL_REQUEST: &str = "fabric:mod_protocol/request/v1";
pub const MOD_PROTOCOL_RESPONSE: &str = "fabric:mod_protocol/response/v1";

/// Whether this launch joins an FC server.
pub fn enabled() -> bool {
    std::env::var_os("FUSION_FC").is_some_and(|v| v == "1")
}

/// The channels to answer the server's `minecraft:register` with, or `None` when FC is off or the
/// server does not do Fabric's registry sync.
pub fn answer_register(server_channels: &[u8]) -> Option<Vec<u8>> {
    let answer = answer_register_when(enabled(), server_channels);
    if enabled() {
        log::info!(
            "FC: the server offers {} channels; answering: {}",
            server_channels.split(|b| *b == 0).count(),
            answer.is_some()
        );
    }
    answer
}

fn answer_register_when(on: bool, server_channels: &[u8]) -> Option<Vec<u8>> {
    if !on {
        return None;
    }
    // Each side lists the channels it receives: a Fabric server doing registry sync receives the
    // completion, and this client receives the sync itself.
    let does_sync = server_channels
        .split(|b| *b == 0)
        .any(|name| name == SYNC_COMPLETE.as_bytes());
    let asks_protocols = server_channels
        .split(|b| *b == 0)
        .any(|name| name == MOD_PROTOCOL_RESPONSE.as_bytes());
    does_sync.then(|| {
        let mut channels = SYNC.as_bytes().to_vec();
        channels.push(0);
        channels.extend_from_slice(FABRIC_OPEN_SCREEN.as_bytes());
        if asks_protocols {
            channels.push(0);
            channels.extend_from_slice(MOD_PROTOCOL_REQUEST.as_bytes());
        }
        channels
    })
}

/// The answer to `fabric:mod_protocol/request/v1` (a list of mod id, name, protocol version and
/// the version it requires, then whether a mismatch disconnects): FC's content is made from this
/// server's own mods, so each is answered with the server's own protocol version.
pub fn answer_mod_protocols(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut r = Reader { data, at: 0 };
    let count = r.var_int()?;
    if !(0..=4096).contains(&count) {
        return Err("mod protocols: bad count".into());
    }
    let mut out = Vec::new();
    write_var(&mut out, count as u32);
    for _ in 0..count {
        let id = r.string()?;
        let _name = r.string()?;
        let version = r.string()?;
        let _require = r.string()?;
        write_text(&mut out, &id);
        write_text(&mut out, &version);
    }
    let _disconnect = r.byte()?;
    if r.at != data.len() {
        return Err("mod protocols: bytes left over".into());
    }
    write_var(&mut out, 0); // no mod here that the server lacks
    log::info!("FC: answered the server's {count} mod protocols");
    Ok(out)
}

fn write_var(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn write_text(out: &mut Vec<u8>, s: &str) {
    write_var(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

/// What a `fabric:registry/sync` payload says: for each registry, its entries and raw ids.
#[derive(Debug, Default, PartialEq)]
pub struct SyncedIds {
    pub registries: Vec<(String, Vec<(String, i32)>)>,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn var_int(&mut self) -> Result<i32, String> {
        let mut value: u32 = 0;
        for shift in (0..35).step_by(7) {
            let byte = *self.data.get(self.at).ok_or("registry sync: cut short")?;
            self.at += 1;
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value as i32);
            }
        }
        Err("registry sync: var int too long".into())
    }

    fn string(&mut self) -> Result<String, String> {
        let len = self.var_int()?;
        let len = usize::try_from(len).map_err(|_| "registry sync: negative length")?;
        let end = self.at.checked_add(len).ok_or("registry sync: length")?;
        let bytes = self.data.get(self.at..end).ok_or("registry sync: cut short")?;
        self.at = end;
        String::from_utf8(bytes.to_vec()).map_err(|_| "registry sync: text is not UTF-8".into())
    }

    fn byte(&mut self) -> Result<u8, String> {
        let byte = *self.data.get(self.at).ok_or("registry sync: cut short")?;
        self.at += 1;
        Ok(byte)
    }
}

fn full(namespace: &str, path: &str) -> String {
    // Fabric writes "" for the minecraft namespace, to save space.
    let namespace = if namespace.is_empty() { "minecraft" } else { namespace };
    format!("{namespace}:{path}")
}

/// Reads Fabric API's `fabric:registry/sync` payload (`RegistrySyncPayload`): a count of
/// registry namespaces; for each, its name and a count of registries; for each registry, its path,
/// an attribute byte and a count of entry namespaces; for each, its name and a count of runs; each
/// run is its first raw id (written as the difference from the registry's last written id, which
/// starts at 0), a length and the paths in it, one id each.
pub fn read_sync(data: &[u8]) -> Result<SyncedIds, String> {
    let mut r = Reader { data, at: 0 };
    let mut out = SyncedIds::default();
    for _ in 0..r.var_int()? {
        let registry_namespace = r.string()?;
        for _ in 0..r.var_int()? {
            let registry_path = r.string()?;
            let _attributes = r.byte()?;
            let mut entries = Vec::new();
            let mut last = 0i32;
            for _ in 0..r.var_int()? {
                let namespace = r.string()?;
                for _ in 0..r.var_int()? {
                    let first = last + r.var_int()?;
                    let length = r.var_int()?;
                    for i in 0..length {
                        let id = first + i;
                        entries.push((full(&namespace, &r.string()?), id));
                        last = id;
                    }
                }
            }
            out.registries
                .push((full(&registry_namespace, &registry_path), entries));
        }
    }
    if r.at != data.len() {
        return Err("registry sync: bytes left over".into());
    }
    Ok(out)
}

/// Checks that each entry that is not vanilla's has, in this game, the raw id the server gave it.
/// `local(registry, id)` is this game's raw id for an entry (`Some(-1)`: this game numbers the
/// registry and lacks the entry). Blocks and items must match: chunks and inventories use their
/// ids all the time. A mod's particles, sounds or entity types this game lacks only matter when
/// the server sends one, so they are returned to be logged, not refused.
pub fn check(ids: &SyncedIds, local: impl Fn(&str, &str) -> Option<i32>) -> Result<Vec<String>, String> {
    let mut missing = Vec::new();
    for (registry, entries) in &ids.registries {
        let strict = matches!(registry.as_str(), "minecraft:block" | "minecraft:item");
        for (id, raw) in entries {
            if id.starts_with("minecraft:") {
                continue;
            }
            match local(registry, id) {
                Some(mine) if mine == *raw => {}
                Some(-1) | None if !strict => missing.push(format!("{registry} {id}")),
                // another number outside blocks and items: 26.4 has one entry per fluid where a world fluid of
                // Fusion has two (source and flowing), so a mod's fluids count differently; what is in the world
                // comes from block states, which match. Noted, not refused.
                Some(mine) if !strict => missing.push(format!("{registry} {id} ({raw} on the server, {mine} here)")),
                Some(mine) if mine != -1 => {
                    return Err(format!(
                        "FC: {registry} {id} is {raw} on the server and {mine} here. Start it again from Igor's Box."
                    ));
                }
                _ => {
                    return Err(format!(
                        "FC: the server has {id} ({registry}) and this game does not. Start it again from Igor's Box."
                    ));
                }
            }
        }
    }
    Ok(missing)
}

/// This game's raw ids, from the resource root's `registries.json` (vanilla's export, with the
/// content mods' entries added): registry -> entry -> raw id.
pub fn local_ids(root: &std::path::Path) -> Result<std::collections::HashMap<String, std::collections::HashMap<String, i32>>, String> {
    let bytes = std::fs::read(root.join("registries.json")).map_err(|e| format!("FC: registries.json: {e}"))?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("FC: registries.json: {e}"))?;
    let mut out = std::collections::HashMap::new();
    for (registry, body) in json.as_object().into_iter().flatten() {
        let entries = body
            .get("entries")
            .and_then(|e| e.as_object())
            .into_iter()
            .flatten()
            .filter_map(|(id, e)| Some((id.clone(), i32::try_from(e.get("protocol_id")?.as_i64()?).ok()?)))
            .collect();
        out.insert(registry.clone(), entries);
    }
    Ok(out)
}

/// The mod entries of the last server's sync: registry -> raw id -> name. Only blocks and items
/// must be in this game's tables; a mod's sound or particle the server sends by raw id is named
/// from here, so the game can find its file in the mod's assets (`sounds.json`, `particles/`).
static SYNCED: std::sync::RwLock<Option<std::collections::HashMap<String, std::collections::HashMap<i32, String>>>> =
    std::sync::RwLock::new(None);

/// The name the FC server gave a mod entry's raw id in `registry`; None for vanilla's or with no FC.
pub fn mod_name(registry: &str, id: i32) -> Option<String> {
    let synced = SYNCED.read().unwrap_or_else(|e| e.into_inner());
    synced.as_ref()?.get(registry)?.get(&id).cloned()
}

/// The raw id the FC server gave a mod entry's name in `registry` (the reverse of [`mod_name`]).
pub fn mod_raw_id(registry: &str, name: &str) -> Option<i32> {
    let synced = SYNCED.read().unwrap_or_else(|e| e.into_inner());
    synced.as_ref()?.get(registry)?.iter().find(|(_, n)| n.as_str() == name).map(|(raw, _)| *raw)
}

/// Fabric API opens an extended menu (one that needs the server's data, `ExtendedMenuType`) with its
/// own packet instead of `ClientboundOpenScreenPacket`: the menu type's name, the container id as a
/// byte, the title, then the mod's data, which only the mod's own screen reads.
pub const FABRIC_OPEN_SCREEN: &str = "fabric-menu-api-v1:open_screen";

/// That packet as the vanilla one, with the server's raw id of the menu type.
pub fn open_screen(data: &[u8]) -> Result<horizon_protocol::packets::play::OpenScreen, String> {
    read_open_screen(data, |menu| mod_raw_id("minecraft:menu", menu))
}

fn read_open_screen(
    data: &[u8],
    raw_id: impl Fn(&str) -> Option<i32>,
) -> Result<horizon_protocol::packets::play::OpenScreen, String> {
    use horizon_protocol::buf::Codec;
    let mut r = Reader { data, at: 0 };
    let menu = r.string()?;
    let container = i32::from(r.byte()? as i8);
    let mut nbt = horizon_protocol::buf::Reader::new(&data[r.at..]);
    let title = horizon_protocol::buf::TrustedNbt::read(&mut nbt).map_err(|e| format!("open screen title: {e}"))?;
    let raw = raw_id(&menu).ok_or_else(|| format!("open screen: the server did not sync menu {menu}"))?;
    Ok(horizon_protocol::packets::play::OpenScreen { container, menu: raw, title })
}

fn keep(ids: &SyncedIds) {
    let mods = ids
        .registries
        .iter()
        .map(|(registry, entries)| {
            let named = entries
                .iter()
                .filter(|(id, _)| !id.starts_with("minecraft:"))
                .map(|(id, raw)| (*raw, id.clone()))
                .collect();
            (registry.clone(), named)
        })
        .collect();
    *SYNCED.write().unwrap_or_else(|e| e.into_inner()) = Some(mods);
}

/// The server's `fabric:registry/sync`: read it and check it against this game's ids.
pub fn accept(data: &[u8], root: &std::path::Path) -> Result<(), String> {
    let ids = read_sync(data)?;
    keep(&ids);
    let local = local_ids(root)?;
    let mods: usize = ids.registries.iter().map(|(_, e)| e.iter().filter(|(id, _)| !id.starts_with("minecraft:")).count()).sum();
    let missing = check(&ids, |registry, id| {
        let entries = local.get(registry)?;
        if entries.is_empty() {
            return None;
        }
        Some(entries.get(id).copied().unwrap_or(-1))
    })?;
    log::info!("FC: the server's mod blocks and items match this game's ({mods} mod registry entries)");
    if !missing.is_empty() {
        log::warn!(
            "FC: {} mod entries this game has no table for or numbers differently (sounds and particles are found by name in the mods' files): {}",
            missing.len(),
            missing.join(", ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn opens_fabrics_extended_menu_as_the_vanilla_packet() {
        use horizon_protocol::buf::Codec;
        let title = horizon_core::nbt::Tag::String("Cooking Pot".into());
        let mut p = Vec::new();
        text(&mut p, "farmersdelight:cooking_pot");
        p.push(3);
        let mut w = horizon_protocol::buf::Writer::new();
        horizon_protocol::buf::TrustedNbt::write(&title, &mut w);
        p.extend_from_slice(&w.data);
        p.extend_from_slice(&[0, 0, 0, 7, 0, 0, 0, 2]); // the mod's data: a block position
        let open = read_open_screen(&p, |m| (m == "farmersdelight:cooking_pot").then_some(41)).unwrap();
        assert_eq!((open.container, open.menu, open.title), (3, 41, title));
        assert!(read_open_screen(&p, |_| None).is_err());
    }

    #[test]
    fn answers_the_servers_mod_protocols_with_its_own_versions() {
        let mut p = Vec::new();
        var(&mut p, 1);
        for t in ["travelersbackpack:travelersbackpack", "Traveler's Backpack", "11.5.3", "=11.5.3"] {
            text(&mut p, t);
        }
        p.push(1); // disconnect on a mismatch
        let mut want = Vec::new();
        var(&mut want, 1);
        text(&mut want, "travelersbackpack:travelersbackpack");
        text(&mut want, "11.5.3");
        var(&mut want, 0);
        assert_eq!(answer_mod_protocols(&p), Ok(want));
        assert!(answer_mod_protocols(&p[..p.len() - 1]).is_err());
        // the request channel is answered only when the server takes the response
        let channels = format!("{SYNC_COMPLETE}\0{MOD_PROTOCOL_RESPONSE}");
        assert_eq!(
            answer_register_when(true, channels.as_bytes()).unwrap(),
            format!("{SYNC}\0{FABRIC_OPEN_SCREEN}\0{MOD_PROTOCOL_REQUEST}").into_bytes()
        );
    }

    #[test]
    fn names_a_mod_sound_or_particle_by_the_servers_raw_id() {
        let ids = SyncedIds {
            registries: vec![
                ("minecraft:sound_event".into(), vec![("minecraft:ambient.cave".into(), 0), ("fctest:ping".into(), 1800)]),
                ("minecraft:particle_type".into(), vec![("fctest:spark".into(), 120)]),
            ],
        };
        keep(&ids);
        assert_eq!(mod_name("minecraft:sound_event", 1800).as_deref(), Some("fctest:ping"));
        assert_eq!(mod_name("minecraft:particle_type", 120).as_deref(), Some("fctest:spark"));
        // vanilla's entries are the game's own table's, never named from here
        assert_eq!(mod_name("minecraft:sound_event", 0), None);
        assert_eq!(mod_name("minecraft:particle_type", 1800), None);
    }

    use super::*;

    fn var(out: &mut Vec<u8>, mut v: u32) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }
    fn text(out: &mut Vec<u8>, s: &str) {
        var(out, s.len() as u32);
        out.extend_from_slice(s.as_bytes());
    }

    #[test]
    fn answers_only_a_fabric_server_and_only_when_asked() {
        assert_eq!(answer_register_when(false, b"fabric:registry/sync/complete\0c:version"), None);
        assert_eq!(answer_register_when(true, b"fabric:registry/sync"), None);
        assert_eq!(
            answer_register_when(true, b"c:version\0fabric:registry/sync/complete"),
            Some(format!("{SYNC}\0{FABRIC_OPEN_SCREEN}").into_bytes())
        );
        assert_eq!(answer_register_when(true, b"c:version\0c:register"), None);
    }

    #[test]
    fn reads_the_payload_and_checks_the_ids() {
        // minecraft:block with fctest:aa_pillar 1311 and fctest:zz_glow_block 1312.
        let mut p = Vec::new();
        var(&mut p, 1); // registry namespaces
        text(&mut p, ""); // "minecraft", optimized
        var(&mut p, 1); // registries
        text(&mut p, "block");
        p.push(0); // attributes
        var(&mut p, 1); // entry namespaces
        text(&mut p, "fctest");
        var(&mut p, 1); // runs
        var(&mut p, 1311); // first id - last, last = 0
        var(&mut p, 2);
        text(&mut p, "aa_pillar");
        text(&mut p, "zz_glow_block");
        let ids = read_sync(&p).unwrap();
        assert_eq!(
            ids.registries,
            vec![(
                "minecraft:block".to_string(),
                vec![
                    ("fctest:aa_pillar".to_string(), 1311),
                    ("fctest:zz_glow_block".to_string(), 1312)
                ]
            )]
        );
        let ours = |_: &str, id: &str| match id {
            "fctest:aa_pillar" => Some(1311),
            "fctest:zz_glow_block" => Some(1312),
            _ => None,
        };
        assert_eq!(check(&ids, ours), Ok(vec![]));
        let swapped = |_: &str, id: &str| match id {
            "fctest:aa_pillar" => Some(1312),
            _ => Some(1311),
        };
        assert!(check(&ids, swapped).unwrap_err().contains("aa_pillar"));
        assert!(check(&ids, |_: &str, _: &str| None).unwrap_err().contains("does not"));
        // a particle this game lacks is noted, not refused
        let particles = SyncedIds {
            registries: vec![("minecraft:particle_type".into(), vec![("bop:blood".into(), 128)])],
        };
        assert_eq!(check(&particles, |_: &str, _: &str| Some(-1)), Ok(vec!["minecraft:particle_type bop:blood".to_string()]));
        // a fluid numbered differently (Fusion's world fluids have a flowing entry 26.4 does not) is noted too
        let fluids = SyncedIds {
            registries: vec![("minecraft:fluid".into(), vec![("bop:liquid_null".into(), 4)])],
        };
        assert_eq!(
            check(&fluids, |_: &str, _: &str| Some(5)),
            Ok(vec!["minecraft:fluid bop:liquid_null (4 on the server, 5 here)".to_string()])
        );
        assert!(read_sync(&p[..p.len() - 1]).is_err());
    }
}
