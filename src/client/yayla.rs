//! HATTR: Yayla — client-side contexts that group workspaces and machines.
//!
//! A yayla is TUI/client presentation state (see AGENTS.md runtime/client
//! boundary): servers keep owning workspaces; the client only decides which
//! endpoints and workspaces are shown. Saved machine definitions stay in the
//! shared endpoint catalog; each yayla activates its own subset.
//!
//! Workspaces that are not assigned to any yayla are shown in the default
//! yayla, so nothing ever disappears from view.

// Faz 2 wires load/store and set_local into the client; until then some items are unused.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::endpoint::{ClientEndpointId, ProfileId};

const BOOK_VERSION: u32 = 1;
const MAX_BOOK_BYTES: u64 = 64 * 1024;
pub(crate) const MAX_YAYLAS: usize = 32;
const MAX_LABEL_CHARS: usize = 48;
const MAX_SHORT_CHARS: usize = 3;
const DEFAULT_LABEL: &str = "Ana";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Yayla {
    pub(crate) id: ProfileId,
    pub(crate) label: String,
    /// Up to three characters shown in the switcher rail.
    pub(crate) short: String,
    /// Accent color as `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) color: Option<String>,
    /// Whether the local machine is shown in this yayla.
    pub(crate) local: bool,
    /// Saved SSH machines active in this yayla.
    #[serde(default)]
    pub(crate) machines: BTreeSet<ProfileId>,
    /// Workspace ids per endpoint storage key (`local`, `ssh:<id>`).
    #[serde(default)]
    pub(crate) workspaces: BTreeMap<String, BTreeSet<String>>,
}

impl Yayla {
    fn new(label: &str) -> Self {
        Self {
            id: ProfileId::generate(),
            label: label.trim().to_string(),
            short: short_from_label(label),
            color: None,
            local: true,
            machines: BTreeSet::new(),
            workspaces: BTreeMap::new(),
        }
    }

    pub(crate) fn shows_endpoint(&self, endpoint: &ClientEndpointId) -> bool {
        match endpoint {
            ClientEndpointId::Local => self.local,
            ClientEndpointId::Ssh(profile) => self.machines.contains(profile),
        }
    }

    fn owns_workspace(&self, endpoint: &ClientEndpointId, workspace_id: &str) -> bool {
        self.workspaces
            .get(&endpoint.storage_key())
            .is_some_and(|ids| ids.contains(workspace_id))
    }

    fn validate(&self) -> Result<(), String> {
        let label = self.label.trim();
        if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
            return Err(format!(
                "yayla label must be 1..={MAX_LABEL_CHARS} characters"
            ));
        }
        if label.chars().any(char::is_control) {
            return Err("yayla label must not contain control characters".into());
        }
        let short = self.short.chars().count();
        if short == 0 || short > MAX_SHORT_CHARS || self.short.chars().any(char::is_control) {
            return Err(format!(
                "yayla short name must be 1..={MAX_SHORT_CHARS} printable characters"
            ));
        }
        if let Some(color) = &self.color {
            parse_hex_color(color)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct YaylaBook {
    version: u32,
    current: ProfileId,
    default: ProfileId,
    yaylas: Vec<Yayla>,
}

impl YaylaBook {
    /// First run: one default yayla that shows local and every saved machine
    /// that is currently enabled, so the view matches upstream herdr.
    pub(crate) fn initial<'a>(enabled_machines: impl IntoIterator<Item = &'a ProfileId>) -> Self {
        let mut yayla = Yayla::new(DEFAULT_LABEL);
        yayla.machines = enabled_machines.into_iter().cloned().collect();
        Self {
            version: BOOK_VERSION,
            current: yayla.id.clone(),
            default: yayla.id.clone(),
            yaylas: vec![yayla],
        }
    }

    pub(crate) fn yaylas(&self) -> &[Yayla] {
        &self.yaylas
    }

    pub(crate) fn current(&self) -> &Yayla {
        self.get(&self.current)
            .expect("validated book always contains its current yayla")
    }

    pub(crate) fn current_index(&self) -> usize {
        self.index_of(&self.current).unwrap_or(0)
    }

    pub(crate) fn is_default(&self, id: &ProfileId) -> bool {
        &self.default == id
    }

    pub(crate) fn get(&self, id: &ProfileId) -> Option<&Yayla> {
        self.yaylas.iter().find(|yayla| &yayla.id == id)
    }

    fn get_mut(&mut self, id: &ProfileId) -> Result<&mut Yayla, String> {
        self.yaylas
            .iter_mut()
            .find(|yayla| &yayla.id == id)
            .ok_or_else(|| format!("unknown yayla {id}"))
    }

    fn index_of(&self, id: &ProfileId) -> Option<usize> {
        self.yaylas.iter().position(|yayla| &yayla.id == id)
    }

    // ---- switching -------------------------------------------------------

    pub(crate) fn switch_to(&mut self, id: &ProfileId) -> bool {
        if self.get(id).is_none() || &self.current == id {
            return false;
        }
        self.current = id.clone();
        true
    }

    /// Select by 0-based position (keyboard `1..9`).
    pub(crate) fn switch_to_index(&mut self, index: usize) -> bool {
        match self.yaylas.get(index).map(|yayla| yayla.id.clone()) {
            Some(id) => self.switch_to(&id),
            None => false,
        }
    }

    pub(crate) fn switch_relative(&mut self, delta: isize) -> bool {
        let len = self.yaylas.len() as isize;
        if len < 2 {
            return false;
        }
        let next = (self.current_index() as isize + delta).rem_euclid(len) as usize;
        self.switch_to_index(next)
    }

    // ---- editing ---------------------------------------------------------

    pub(crate) fn add(&mut self, label: &str) -> Result<ProfileId, String> {
        if self.yaylas.len() >= MAX_YAYLAS {
            return Err(format!("at most {MAX_YAYLAS} yaylas are supported"));
        }
        let yayla = Yayla::new(label);
        yayla.validate()?;
        let id = yayla.id.clone();
        self.yaylas.push(yayla);
        Ok(id)
    }

    pub(crate) fn remove(&mut self, id: &ProfileId) -> Result<(), String> {
        if self.yaylas.len() == 1 {
            return Err("the last yayla cannot be removed".into());
        }
        let index = self
            .index_of(id)
            .ok_or_else(|| format!("unknown yayla {id}"))?;
        self.yaylas.remove(index);
        let fallback = self.yaylas[0].id.clone();
        if &self.default == id {
            self.default = fallback.clone();
        }
        if &self.current == id {
            self.current = self.default.clone();
        }
        Ok(())
    }

    pub(crate) fn rename(&mut self, id: &ProfileId, label: &str) -> Result<(), String> {
        let yayla = self.get_mut(id)?;
        let mut next = yayla.clone();
        next.label = label.trim().to_string();
        next.validate()?;
        *yayla = next;
        Ok(())
    }

    pub(crate) fn set_short(&mut self, id: &ProfileId, short: &str) -> Result<(), String> {
        let yayla = self.get_mut(id)?;
        let mut next = yayla.clone();
        next.short = short.trim().to_string();
        next.validate()?;
        *yayla = next;
        Ok(())
    }

    pub(crate) fn set_color(&mut self, id: &ProfileId, color: Option<&str>) -> Result<(), String> {
        if let Some(color) = color {
            parse_hex_color(color)?;
        }
        self.get_mut(id)?.color = color.map(str::to_ascii_lowercase);
        Ok(())
    }

    pub(crate) fn set_local(&mut self, id: &ProfileId, shown: bool) -> Result<(), String> {
        self.get_mut(id)?.local = shown;
        Ok(())
    }

    pub(crate) fn set_machine(
        &mut self,
        id: &ProfileId,
        machine: &ProfileId,
        active: bool,
    ) -> Result<(), String> {
        let machines = &mut self.get_mut(id)?.machines;
        if active {
            machines.insert(machine.clone());
        } else {
            machines.remove(machine);
        }
        Ok(())
    }

    // ---- queries used by connection supervision and rendering ------------

    /// Machines that must stay connected: active in *any* yayla, so
    /// background yaylas keep delivering agent notifications.
    pub(crate) fn connected_machines(&self) -> BTreeSet<ProfileId> {
        self.yaylas
            .iter()
            .flat_map(|yayla| yayla.machines.iter().cloned())
            .collect()
    }

    pub(crate) fn shows_endpoint(&self, endpoint: &ClientEndpointId) -> bool {
        self.current().shows_endpoint(endpoint)
    }

    /// Which yaylas show this workspace; unassigned ones belong to the default.
    pub(crate) fn yaylas_showing_workspace(
        &self,
        endpoint: &ClientEndpointId,
        workspace_id: &str,
    ) -> Vec<&ProfileId> {
        let owners: Vec<&ProfileId> = self
            .yaylas
            .iter()
            .filter(|yayla| yayla.owns_workspace(endpoint, workspace_id))
            .map(|yayla| &yayla.id)
            .collect();
        if owners.is_empty() {
            vec![&self.default]
        } else {
            owners
        }
    }

    pub(crate) fn shows_workspace(&self, endpoint: &ClientEndpointId, workspace_id: &str) -> bool {
        self.shows_endpoint(endpoint)
            && self
                .yaylas_showing_workspace(endpoint, workspace_id)
                .contains(&&self.current)
    }

    /// Called when the user creates a workspace while a yayla is active.
    /// Workspaces created in the default yayla stay unassigned.
    pub(crate) fn adopt_workspace(&mut self, endpoint: &ClientEndpointId, workspace_id: &str) {
        if self.current == self.default {
            return;
        }
        let current = self.current.clone();
        if let Ok(yayla) = self.get_mut(&current) {
            yayla
                .workspaces
                .entry(endpoint.storage_key())
                .or_default()
                .insert(workspace_id.to_string());
        }
    }

    pub(crate) fn assign_workspace(
        &mut self,
        id: &ProfileId,
        endpoint: &ClientEndpointId,
        workspace_id: &str,
        member: bool,
    ) -> Result<(), String> {
        let key = endpoint.storage_key();
        let workspaces = &mut self.get_mut(id)?.workspaces;
        if member {
            workspaces
                .entry(key)
                .or_default()
                .insert(workspace_id.to_string());
        } else if let Some(ids) = workspaces.get_mut(&key) {
            ids.remove(workspace_id);
            if ids.is_empty() {
                workspaces.remove(&key);
            }
        }
        Ok(())
    }

    /// Drop workspace ids an endpoint no longer reports. Returns true if changed.
    pub(crate) fn prune_workspaces<'a>(
        &mut self,
        endpoint: &ClientEndpointId,
        live: impl IntoIterator<Item = &'a str>,
    ) -> bool {
        let live: BTreeSet<&str> = live.into_iter().collect();
        let key = endpoint.storage_key();
        let mut changed = false;
        for yayla in &mut self.yaylas {
            if let Some(ids) = yayla.workspaces.get_mut(&key) {
                let before = ids.len();
                ids.retain(|id| live.contains(id.as_str()));
                changed |= ids.len() != before;
                if ids.is_empty() {
                    yayla.workspaces.remove(&key);
                }
            }
        }
        changed
    }

    /// Drop machines that were deleted from the endpoint catalog.
    pub(crate) fn prune_machines<'a>(
        &mut self,
        saved: impl IntoIterator<Item = &'a ProfileId>,
    ) -> bool {
        let saved: BTreeSet<&ProfileId> = saved.into_iter().collect();
        let mut changed = false;
        for yayla in &mut self.yaylas {
            let before = yayla.machines.len();
            yayla.machines.retain(|machine| saved.contains(machine));
            changed |= yayla.machines.len() != before;
            let workspace_keys_before = yayla.workspaces.len();
            yayla.workspaces.retain(|key, _| {
                key == "local"
                    || key
                        .strip_prefix("ssh:")
                        .and_then(|id| ProfileId::parse(id).ok())
                        .is_some_and(|id| saved.contains(&id))
            });
            changed |= yayla.workspaces.len() != workspace_keys_before;
        }
        changed
    }

    // ---- persistence -----------------------------------------------------

    fn validate(&self) -> Result<(), String> {
        if self.version != BOOK_VERSION {
            return Err(format!(
                "unsupported yayla book version {}; expected {BOOK_VERSION}",
                self.version
            ));
        }
        if self.yaylas.is_empty() || self.yaylas.len() > MAX_YAYLAS {
            return Err(format!("yayla book must hold 1..={MAX_YAYLAS} yaylas"));
        }
        let mut seen = BTreeSet::new();
        for yayla in &self.yaylas {
            yayla.validate()?;
            if !seen.insert(&yayla.id) {
                return Err(format!("duplicate yayla id {}", yayla.id));
            }
        }
        if !seen.contains(&self.current) || !seen.contains(&self.default) {
            return Err("yayla book references an unknown current/default yayla".into());
        }
        Ok(())
    }

    /// Load the book, or `None` if it does not exist yet.
    pub(crate) fn load() -> Result<Option<Self>, String> {
        Self::load_from_path(&book_path())
    }

    pub(crate) fn store(&self) -> Result<(), String> {
        self.store_to_path(&book_path())
    }

    fn load_from_path(path: &Path) -> Result<Option<Self>, String> {
        let content = match std::fs::read(path) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("failed to read yayla book: {error}")),
        };
        if content.len() as u64 > MAX_BOOK_BYTES {
            return Err("yayla book exceeds the storage limit".into());
        }
        let book: Self = serde_json::from_slice(&content)
            .map_err(|error| format!("stored yayla book is invalid: {error}"))?;
        book.validate()?;
        Ok(Some(book))
    }

    fn store_to_path(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let content = serde_json::to_vec_pretty(self)
            .map_err(|error| format!("failed to encode yayla book: {error}"))?;
        super::endpoint::store_private_json(path, &content, "yayla book")
    }
}

pub(crate) fn book_path() -> PathBuf {
    crate::config::state_dir().join("client").join("yaylas.json")
}

fn short_from_label(label: &str) -> String {
    let words: Vec<&str> = label.split_whitespace().collect();
    let short: String = if words.len() >= 2 {
        words.iter().filter_map(|word| word.chars().next()).take(2).collect()
    } else {
        label.trim().chars().take(2).collect()
    };
    let short = short.to_uppercase();
    if short.is_empty() {
        "?".into()
    } else {
        short.chars().take(MAX_SHORT_CHARS).collect()
    }
}

pub(crate) fn parse_hex_color(color: &str) -> Result<(u8, u8, u8), String> {
    let hex = color
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| format!("yayla color must look like #rrggbb, got {color:?}"))?;
    let channel = |range: std::ops::Range<usize>| u8::from_str_radix(&hex[range], 16).unwrap();
    Ok((channel(0..2), channel(2..4), channel(4..6)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> ProfileId {
        ProfileId::generate()
    }

    fn ssh(id: &ProfileId) -> ClientEndpointId {
        ClientEndpointId::Ssh(id.clone())
    }

    #[test]
    fn initial_book_shows_everything_like_upstream() {
        let (a, b) = (machine(), machine());
        let book = YaylaBook::initial([&a, &b]);
        assert_eq!(book.yaylas().len(), 1);
        assert_eq!(book.current().label, "Ana");
        assert!(book.shows_endpoint(&ClientEndpointId::Local));
        assert!(book.shows_endpoint(&ssh(&a)));
        assert!(book.shows_workspace(&ClientEndpointId::Local, "w1"));
        assert!(book.shows_workspace(&ssh(&b), "w9"));
    }

    #[test]
    fn workspaces_created_in_a_yayla_are_hidden_elsewhere() {
        let mut book = YaylaBook::initial([]);
        let ana = book.current().id.clone();
        let work = book.add("Proje 1").unwrap();
        assert!(book.switch_to(&work));
        book.adopt_workspace(&ClientEndpointId::Local, "w-work");

        assert!(book.shows_workspace(&ClientEndpointId::Local, "w-work"));
        assert!(!book.shows_workspace(&ClientEndpointId::Local, "w-unassigned"));

        book.switch_to(&ana);
        assert!(!book.shows_workspace(&ClientEndpointId::Local, "w-work"));
        assert!(book.shows_workspace(&ClientEndpointId::Local, "w-unassigned"));
    }

    #[test]
    fn adopting_in_default_yayla_keeps_workspace_unassigned() {
        let mut book = YaylaBook::initial([]);
        book.adopt_workspace(&ClientEndpointId::Local, "w1");
        assert!(book.current().workspaces.is_empty());
    }

    #[test]
    fn same_machine_active_in_two_yaylas_independently() {
        let win = machine();
        let mut book = YaylaBook::initial([]);
        let p1 = book.add("Proje 1").unwrap();
        let p2 = book.add("Proje 2").unwrap();
        book.set_machine(&p1, &win, true).unwrap();
        book.set_machine(&p2, &win, true).unwrap();
        book.assign_workspace(&p1, &ssh(&win), "a", true).unwrap();
        book.assign_workspace(&p2, &ssh(&win), "b", true).unwrap();

        book.switch_to(&p1);
        assert!(book.shows_workspace(&ssh(&win), "a"));
        assert!(!book.shows_workspace(&ssh(&win), "b"));
        book.switch_to(&p2);
        assert!(book.shows_workspace(&ssh(&win), "b"));
        assert!(!book.shows_workspace(&ssh(&win), "a"));
    }

    #[test]
    fn background_yayla_machines_stay_connected() {
        let (a, b) = (machine(), machine());
        let mut book = YaylaBook::initial([&a]);
        let other = book.add("Kişisel").unwrap();
        book.set_machine(&other, &b, true).unwrap();
        assert_eq!(book.connected_machines(), [a.clone(), b.clone()].into());
        assert!(!book.shows_endpoint(&ssh(&b)));
    }

    #[test]
    fn switching_wraps_and_selects_by_index() {
        let mut book = YaylaBook::initial([]);
        book.add("B").unwrap();
        book.add("C").unwrap();
        assert!(book.switch_relative(-1));
        assert_eq!(book.current().label, "C");
        assert!(book.switch_relative(1));
        assert_eq!(book.current().label, "Ana");
        assert!(book.switch_to_index(1));
        assert_eq!(book.current().label, "B");
        assert!(!book.switch_to_index(7));
    }

    #[test]
    fn removing_current_or_default_falls_back_safely() {
        let mut book = YaylaBook::initial([]);
        let ana = book.current().id.clone();
        let work = book.add("İş").unwrap();
        book.switch_to(&work);
        book.remove(&work).unwrap();
        assert_eq!(book.current().id, ana);
        assert!(book.remove(&ana).is_err());

        let other = book.add("Diğer").unwrap();
        book.remove(&ana).unwrap();
        assert!(book.is_default(&other));
        assert_eq!(book.current().id, other);
    }

    #[test]
    fn pruning_drops_stale_workspaces_and_deleted_machines() {
        let (keep, gone) = (machine(), machine());
        let mut book = YaylaBook::initial([&keep, &gone]);
        let p = book.add("P").unwrap();
        book.assign_workspace(&p, &ClientEndpointId::Local, "live", true).unwrap();
        book.assign_workspace(&p, &ClientEndpointId::Local, "dead", true).unwrap();
        book.assign_workspace(&p, &ssh(&gone), "x", true).unwrap();

        assert!(book.prune_workspaces(&ClientEndpointId::Local, ["live"]));
        assert!(book.prune_machines([&keep]));
        let yayla = book.get(&p).unwrap();
        assert_eq!(yayla.workspaces.len(), 1);
        assert_eq!(yayla.workspaces["local"], ["live".to_string()].into());
        assert!(!book.connected_machines().contains(&gone));
    }

    #[test]
    fn short_names_and_colors_validate() {
        assert_eq!(short_from_label("Proje 1"), "P1");
        assert_eq!(short_from_label("kişisel"), "KI");
        let mut book = YaylaBook::initial([]);
        let id = book.current().id.clone();
        assert!(book.set_color(&id, Some("#1E90FF")).is_ok());
        assert_eq!(book.current().color.as_deref(), Some("#1e90ff"));
        assert!(book.set_color(&id, Some("blue")).is_err());
        assert!(book.set_short(&id, "TOOLONG").is_err());
        assert!(book.rename(&id, "  ").is_err());
    }

    #[test]
    fn book_roundtrips_and_rejects_corruption() {
        let dir = std::env::temp_dir().join(format!("hattr-yayla-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("yaylas.json");
        assert_eq!(YaylaBook::load_from_path(&path).unwrap(), None);

        let m = machine();
        let mut book = YaylaBook::initial([&m]);
        let p = book.add("Proje 1").unwrap();
        book.set_color(&p, Some("#ff8800")).unwrap();
        book.assign_workspace(&p, &ssh(&m), "w", true).unwrap();
        book.store_to_path(&path).unwrap();
        assert_eq!(YaylaBook::load_from_path(&path).unwrap(), Some(book));

        std::fs::write(&path, br#"{"version":99,"current":"x","default":"x","yaylas":[]}"#)
            .unwrap();
        assert!(YaylaBook::load_from_path(&path).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
