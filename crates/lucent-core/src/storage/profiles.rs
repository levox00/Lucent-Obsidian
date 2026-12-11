//! Profiles (« Travail », « Jeu », « Cours »…): whole dock setups saved under a name and switched in one click.
//! A profile is a copy of the stored pieces that make the dock: the settings, the widget layout, the dock pins, the
//! Start menu pins and its folders / order. Kept in `kv.profiles` as `{ "active": name, "list": [Profile] }`.
//! Switching saves the current setup into the active profile first, so nothing changed since is lost.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::db::Db;
use super::settings::Settings;

/// The kv keys a profile copies.
pub const KV_KEYS: [&str; 4] = ["settings", "layout", "pinned_apps", "start_pins"];
/// The notes a profile copies (Start menu folders and order).
pub const NOTE_KEYS: [&str; 2] = ["start-folders", "start-order"];

pub type Setup = BTreeMap<String, String>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// Raw stored text by key (kv keys and note ids); a key missing here is left as it is on switch.
    pub data: Setup,
}

impl Profile {
    pub fn has_changes(&self, setup: &Setup) -> bool {
        setup.iter().any(|(key, value)| {
            let Some(saved) = self.data.get(key) else { return true };
            if saved == value {
                return false;
            }
            if key == "settings" {
                let as_settings = |s| serde_json::to_value(Settings::parse(s).0).ok();
                return as_settings(saved) != as_settings(value);
            }
            // The profile stores raw JSON. Formatting and object key order are immaterial.
            let as_json = |s: &str| {
                if key.starts_with("note:") && s.is_empty() {
                    Ok(Value::Array(Vec::new()))
                } else {
                    serde_json::from_str::<Value>(s)
                }
            };
            !matches!((as_json(saved), as_json(value)), (Ok(a), Ok(b)) if a == b)
        }) || self.data.keys().any(|k| setup_key(k) && !setup.contains_key(k))
    }

    /// Keep the name and any keys written by newer versions of Lucent.
    pub fn save_changes(&mut self, setup: Setup) -> bool {
        if !self.has_changes(&setup) {
            return false;
        }
        self.data.retain(|k, _| !setup_key(k));
        self.data.extend(setup);
        true
    }
}

fn setup_key(key: &str) -> bool {
    KV_KEYS.contains(&key) || key.strip_prefix("note:").is_some_and(|k| NOTE_KEYS.contains(&k))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profiles {
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub list: Vec<Profile>,
}

impl Profiles {
    pub fn load(db: &Db) -> Profiles {
        db.kv_get("profiles").and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default()
    }

    pub fn save(&self, db: &Db) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        db.kv_set("profiles", &json).map_err(|e| e.to_string())
    }

    pub fn names(&self) -> Vec<String> {
        self.list.iter().map(|p| p.name.clone()).collect()
    }

    /// `p` replaces the profile of the same name (case-insensitive), else joins the end.
    pub fn upsert(&mut self, p: Profile) {
        match self.list.iter_mut().find(|q| q.name.eq_ignore_ascii_case(&p.name)) {
            Some(q) => *q = p,
            None => self.list.push(p),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.list.retain(|p| !p.name.eq_ignore_ascii_case(name));
        if self.active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(name)) {
            self.active = None;
        }
    }

    /// Renames `old` to `new` (trimmed, not blank, not taken by another profile). False when refused.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        let new = new.trim();
        if new.is_empty() || self.list.iter().any(|p| p.name.eq_ignore_ascii_case(new) && !p.name.eq_ignore_ascii_case(old)) {
            return false;
        }
        let Some(p) = self.list.iter_mut().find(|p| p.name.eq_ignore_ascii_case(old)) else { return false };
        p.name = new.to_string();
        if self.active.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(old)) {
            self.active = Some(new.to_string());
        }
        true
    }

    /// A free name `<base> N` (N from 1).
    pub fn free_name(&self, base: &str) -> String {
        (1..).map(|n| format!("{base} {n}")).find(|n| !self.list.iter().any(|p| p.name.eq_ignore_ascii_case(n))).unwrap_or_default()
    }
}

/// The current setup, including live settings that may still be waiting for their debounced write.
pub fn snapshot(db: &Db, settings: &Settings) -> Result<Setup, serde_json::Error> {
    let mut data = BTreeMap::new();
    data.insert("settings".into(), serde_json::to_string(settings)?);
    for k in KV_KEYS.into_iter().filter(|&k| k != "settings") {
        if let Some(v) = db.kv_get(k) {
            data.insert(k.to_string(), v);
        }
    }
    for k in NOTE_KEYS {
        data.insert(format!("note:{k}"), db.get_note(k));
    }
    Ok(data)
}

/// Writes `p` back as the current setup (the caller then applies it live).
pub fn restore(db: &Db, p: &Profile) -> Result<(), String> {
    for (k, v) in &p.data {
        match k.strip_prefix("note:") {
            Some(note) if NOTE_KEYS.contains(&note) => db.save_note(note, v).map_err(|e| e.to_string())?,
            None if KV_KEYS.contains(&k.as_str()) => db.kv_set(k, v).map_err(|e| e.to_string())?,
            // Unknown keys (a later version's) are skipped, never written blind.
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: &str) -> Profile {
        Profile { name: n.into(), data: Default::default() }
    }

    #[test]
    fn names_stay_unique_and_follow_renames() {
        let mut ps = Profiles::default();
        ps.upsert(p("Travail"));
        ps.upsert(p("travail"));
        assert_eq!(ps.list.len(), 1, "same name, any case, replaces");
        ps.upsert(p("Jeu"));
        ps.active = Some("Jeu".into());
        assert!(!ps.rename("Jeu", "TRAVAIL"), "taken");
        assert!(!ps.rename("Jeu", "  "), "blank");
        assert!(ps.rename("Jeu", "Gaming"));
        assert_eq!(ps.active.as_deref(), Some("Gaming"));
        assert_eq!(ps.free_name("Profil"), "Profil 1");
        ps.upsert(p("Profil 1"));
        assert_eq!(ps.free_name("Profil"), "Profil 2");
        ps.remove("gaming");
        assert_eq!(ps.names(), ["travail", "Profil 1"]);
        assert_eq!(ps.active, None);
    }

    #[test]
    fn saving_changes_updates_the_selected_profile_with_live_settings() {
        let db = Db::open_file(std::path::Path::new(":memory:")).unwrap();
        let mut live = Settings::default();
        live.save(&db).unwrap();
        let original = snapshot(&db, &live).unwrap();
        let mut ps = Profiles { active: Some("Work".into()), ..Profiles::default() };
        ps.upsert(Profile { name: "Work".into(), data: original.clone() });
        ps.upsert(Profile { name: "Gaming".into(), data: original.clone() });
        assert!(!ps.list[1].has_changes(&original));

        live.capture_visible = !live.capture_visible;
        let changed = snapshot(&db, &live).unwrap();
        assert!(ps.list[1].has_changes(&changed));
        assert!(ps.list[1].save_changes(changed.clone()));
        ps.save(&db).unwrap();

        let mut saved = Profiles::load(&db);
        assert_eq!(saved.active.as_deref(), Some("Work"));
        assert_eq!(saved.list[0].data, original);
        assert_eq!(saved.list[1].name, "Gaming");
        assert!(!saved.list[1].save_changes(changed));
        assert_ne!(Settings::load(&db).capture_visible, live.capture_visible);
        restore(&db, &saved.list[1]).unwrap();
        assert_eq!(Settings::load(&db).capture_visible, live.capture_visible);
    }

    #[test]
    fn profile_comparison_ignores_formatting_and_fills_older_settings() {
        let db = Db::open_file(std::path::Path::new(":memory:")).unwrap();
        let old_settings = serde_json::json!({"schema": Settings::default().schema}).to_string();
        let settings = Settings::parse(&old_settings).0;
        db.kv_set("layout", "[{\"span\":\"auto\",\"widgetId\":\"apps\"}]").unwrap();
        let setup = snapshot(&db, &settings).unwrap();
        let mut profile = Profile { name: "Work".into(), data: setup.clone() };
        profile.data.insert("settings".into(), old_settings);
        profile.data.insert("layout".into(), "[ { \"widgetId\": \"apps\", \"span\": \"auto\" } ]".into());
        profile.data.insert("future-key".into(), "true".into());
        profile.data.insert("note:start-order".into(), "[]".into());
        assert!(!profile.has_changes(&setup));

        db.save_note("start-order", "[\"app:example\"]").unwrap();
        assert!(profile.save_changes(snapshot(&db, &settings).unwrap()));
        assert!(profile.data.contains_key("future-key"));
    }
}
