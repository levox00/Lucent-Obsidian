//! Portable dock recipes, compatible with the Lucent v1 recipe file.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lucent_core::i18n::{Lang, ui};
use lucent_core::storage::settings::{
    LYRICS_STYLES, MAX_BAR_EXTRA, MAX_BAR_HEIGHT, MAX_DRAG_OFFSET, MAX_LYRICS_OUTLINE, MAX_START_WIDTH, MIN_BAR_HEIGHT, MIN_LYRICS_OUTLINE, Settings,
};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::settings::{OLD_THEMES, THEMES, TINTS};
use crate::widgets::Item;

const FORMAT: &str = "lucent-recipe";
const VERSION: u64 = 1;
const MAX_BYTES: usize = 256 * 1024;
const MAX_ITEMS: usize = 60;
const SIZES: [&str; 4] = ["xs", "compact", "medium", "large"];
const FILENAME: &str = "lucent-dock.lucent-recipe.json";

#[derive(Debug)]
pub enum Error {
    Size,
    Json,
    Format,
    Version,
    Empty,
    Io(String),
}

impl Error {
    pub fn message(&self, lang: Lang) -> String {
        ui(
            lang,
            match self {
                Self::Size => "recipes.error.size",
                Self::Json => "recipes.error.json",
                Self::Format => "recipes.error.format",
                Self::Version => "recipes.error.version",
                Self::Empty => "recipes.error.empty",
                Self::Io(reason) => return format!("{} · {reason}", ui(lang, "common.error")),
            },
        )
        .into()
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Debug)]
pub enum FileResult {
    Imported(Recipe),
    Exported(PathBuf),
}

#[derive(Clone, Debug, Serialize)]
pub struct Recipe {
    format: &'static str,
    version: u64,
    pub name: String,
    pub description: String,
    settings: Map<String, Value>,
    layout: Vec<Widget>,
    /// Legacy files use an empty layout for appearance only. An explicit clear round-trips an empty Obsidian dock.
    #[serde(rename = "clearLayout", skip_serializing_if = "Option::is_none")]
    clear_layout: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Widget {
    widget_id: &'static str,
    span: &'static str,
}

fn appearance(raw: &Map<String, Value>) -> Map<String, Value> {
    let mut look = Map::new();
    for (key, value) in raw {
        let text = value.as_str().unwrap_or_default();
        let range = |min, max| value.as_f64().is_some_and(|n| (min..=max).contains(&n));
        let valid = match key.as_str() {
            "theme" => THEMES.contains(&text) || OLD_THEMES.contains(&text) || matches!(text, "white" | "midnight" | "ios-glass"),
            "size" => SIZES.contains(&text),
            "position" => matches!(text, "bottom" | "top" | "left" | "right"),
            "glassTint" => TINTS.contains(&text),
            "font" => lucent_render::FONTS.contains(&text),
            "accent" => crate::ui::theme::hex(text).is_some(),
            "autoHideStyle" => matches!(text, "slide" | "fade" | "scale"),
            "windowAnimationSpeed" => matches!(text, "fast" | "normal" | "smooth"),
            "lyricsPlacement" => matches!(text, "dock" | "outside"),
            "lyricsStyle" => LYRICS_STYLES.contains(&text),
            "appsScope" => matches!(text, "all" | "monitor"),
            "windowOverlap" => matches!(text, "float" | "reserve"),
            "dateFormat" => matches!(text, "auto" | "dmy" | "mdy" | "ymd"),
            "minimizedOpacity" => range(0.2, 1.0),
            "timeFormat" => matches!(text, "auto" | "12h" | "24h"),
            "startButtonFit" => matches!(text, "cover" | "contain"),
            "glassFrostLevel" => range(0.0, 1.0),
            "glassRefraction" => range(0.5, 2.0),
            "dockRadius" => range(8.0, 34.0),
            "dockOffset" => range(0.0, MAX_DRAG_OFFSET),
            "dockContentHeight" => range(MIN_BAR_HEIGHT, MAX_BAR_HEIGHT),
            "dockExtraHeight" => range(0.0, MAX_BAR_EXTRA),
            "musicBulge" => range(0.0, 2.0),
            "lyricsOutlineThickness" => range(MIN_LYRICS_OUTLINE, MAX_LYRICS_OUTLINE),
            "volumeStep" => range(1.0, 20.0),
            "appVolumeStep" => matches!(value.as_u64(), Some(1 | 2 | 5)),
            "startButtonWidth" => range(1.0, MAX_START_WIDTH),
            "startSlot" | "appsMax" => value.as_u64().is_some_and(|n| u32::try_from(n).is_ok()),
            "quickToggles" => value.as_array().is_some_and(|items| {
                let known = crate::widgets::system::QUICK_TOGGLES;
                items.len() <= known.len() && items.iter().all(|item| item.as_str().is_some_and(|id| known.contains(&id)))
            }),
            "barText" => text.is_empty() && value.is_string() || crate::ui::theme::hex(text).is_some(),
            "windowGap" => range(0.0, lucent_core::storage::settings::MAX_DOCK_OFFSET),
            "trayIconSize" => matches!(text, "small" | "medium" | "large") || text.parse::<u32>().is_ok_and(|px| (14..=36).contains(&px)),
            "adaptiveKeepStretched" | "adaptiveSplitStretch" | "hideIdleMedia" | "ambianceCover"
            | "glassBulge"
            | "iconMagnify"
            | "iconMagnifyInPlace"
            | "clearMode"
            | "musicAmbiance"
            | "autoHideDock"
            | "fullWidth"
            | "adaptiveBar"
            | "barOutline"
            | "soundWave"
            | "appPreviewControls"
            | "hideOnMaximized"
            | "dimMinimized"
            | "hideOnFullscreen"
            | "fullscreenDwellReveal"
            | "keepOtherScreens"
            | "desktopOnly"
            | "lockWidgets"
            | "accentControls"
            | "showLyrics"
            | "lyricsOutline"
            | "startButtonRound"
            | "startButtonWindowsLogo" => value.is_boolean(),
            _ => false,
        };
        if valid {
            let normalized = match (key.as_str(), text) {
                ("theme", "white") => json!("frost"),
                ("theme", "midnight") => json!("obsidian"),
                ("theme", "ios-glass") => json!("matte-glass"),
                _ => value.clone(),
            };
            look.insert(key.clone(), normalized);
        }
    }
    look
}

fn clean_text(value: &str, limit: usize) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .chars()
        .take(limit)
        .collect()
}

fn layout<'a>(items: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<Widget> {
    let mut apps = false;
    items
        .take(MAX_ITEMS)
        .filter_map(|(id, span)| {
            let def = crate::picker::def(id)?;
            if def.id == "apps" && std::mem::replace(&mut apps, true) {
                return None;
            }
            let sizes = def.sizes;
            let span = sizes.iter().copied().find(|&s| s == span).unwrap_or(sizes[0]);
            Some(Widget { widget_id: def.id, span })
        })
        .collect()
}

impl Recipe {
    pub fn capture(lang: Lang, settings: &Settings, items: &[Item]) -> Result<Self, Error> {
        if items.len() > MAX_ITEMS {
            return Err(Error::Size);
        }
        let Value::Object(mut settings_json) = serde_json::to_value(settings).map_err(|_| Error::Json)? else {
            return Err(Error::Format);
        };
        let (size, _) = settings.size.split_once('/').unwrap_or((&settings.size, ""));
        settings_json.insert("size".into(), json!(if SIZES.contains(&size) { size } else { "medium" }));
        settings_json.insert("dockContentHeight".into(), json!(settings.dock_content_height()));
        settings_json.insert("dockExtraHeight".into(), json!(settings.dock_extra_height()));
        Ok(Self {
            format: FORMAT,
            version: VERSION,
            name: ui(lang, "recipes.myDock").into(),
            description: String::new(),
            settings: appearance(&settings_json),
            layout: layout(items.iter().map(|item| (item.widget.as_str(), item.span.as_str()))),
            clear_layout: items.is_empty().then_some(true),
        })
    }

    fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Size);
        }
        let data: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).map_err(|_| Error::Json)?;
        let portable = data.get("schema_version").is_some();
        if portable {
            if data["schema_version"].as_u64() != Some(lucent_core::storage::portable::SCHEMA_VERSION.into()) {
                return Err(Error::Version);
            }
        } else if !matches!(data["format"].as_str(), Some(FORMAT | "wingloss-recipe" | "winglass-recipe")) {
            return Err(Error::Format);
        }
        if !portable && data["version"].as_u64() != Some(VERSION) {
            return Err(Error::Version);
        }
        let settings = data["settings"].as_object().map(appearance).unwrap_or_default();
        let raw_layout = data["layout"].as_array();
        let layout = layout(raw_layout.into_iter().flatten().map(|item| {
            (
                item["widgetId"].as_str().unwrap_or_default(),
                item["span"].as_str().unwrap_or_default(),
            )
        }));
        let clear_layout = (raw_layout.is_some_and(Vec::is_empty) && data["clearLayout"].as_bool() == Some(true)).then_some(true);
        if layout.is_empty() && settings.is_empty() && clear_layout.is_none() {
            return Err(Error::Empty);
        }
        Ok(Self {
            format: FORMAT,
            version: VERSION,
            name: clean_text(data["name"].as_str().unwrap_or_default(), 60),
            description: clean_text(data["description"].as_str().unwrap_or_default(), 200),
            settings,
            layout,
            clear_layout,
        })
    }

    pub fn has_layout(&self) -> bool {
        !self.layout.is_empty() || self.clear_layout == Some(true)
    }

    pub fn display_name(&self, lang: Lang) -> &str {
        if self.name.is_empty() {
            ui(lang, "recipes.untitled")
        } else {
            &self.name
        }
    }

    pub fn items(&self) -> Vec<Item> {
        let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
        self.layout
            .iter()
            .enumerate()
            .map(|(i, item)| Item {
                instance: format!("{}-{stamp:x}{i:x}", item.widget_id),
                widget: item.widget_id.into(),
                span: crate::picker::span_of(item.span),
            })
            .collect()
    }

    pub fn apply(&self, settings: &mut Settings) -> Result<(), Error> {
        let Value::Object(mut current) = serde_json::to_value(&*settings).map_err(|_| Error::Json)? else {
            return Err(Error::Format);
        };
        current.extend(self.settings.clone());
        let mut updated: Settings = serde_json::from_value(Value::Object(current)).map_err(|_| Error::Json)?;
        if let Some(height) = self.settings.get("dockContentHeight").and_then(Value::as_f64) {
            updated.set_dock_content_height(height);
        }
        if let Some(extra) = self.settings.get("dockExtraHeight").and_then(Value::as_f64) {
            updated.set_dock_extra_height(extra);
        }
        *settings = updated;
        Ok(())
    }

    fn read(path: &Path) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        File::open(path)?.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Self::parse(&bytes)
    }

    fn write(&self, path: &Path) -> Result<(), Error> {
        // Export only the portable appearance subset. Instance ids are new and reveal no local profile data.
        let mut file = json!({
            "schema_version": lucent_core::storage::portable::SCHEMA_VERSION,
            "app_version": env!("CARGO_PKG_VERSION"),
            "exported_at": chrono::Utc::now().to_rfc3339(),
            "preset": true, "name": self.name, "description": self.description,
            "settings": self.settings,
        });
        if self.has_layout() {
            file["layout"] = serde_json::from_str(&crate::widgets::layout_json(&self.items())).map_err(|_| Error::Json)?;
            if self.layout.is_empty() { file["clearLayout"] = json!(true); }
        }
        let bytes = serde_json::to_vec_pretty(&file).map_err(|_| Error::Json)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::Size);
        }
        let tmp = path.with_extension(format!(
            "lucent-{}-{}.tmp",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        let result = written.and_then(|_| std::fs::rename(&tmp, path));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result.map_err(Error::from)
    }
}

pub fn directory() -> PathBuf {
    lucent_core::storage::db::data_dir().join("recipes")
}

pub fn saved(dir: &Path) -> Result<Vec<Recipe>, Error> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) && entry.file_type()?.is_file() {
            files.push(entry.path());
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    // Future or unreadable files stay in the directory for a version that can open them.
    Ok(files.iter().filter_map(|path| Recipe::read(path).ok()).collect())
}

pub fn save_local(dir: &Path, mut recipe: Recipe, name: &str) -> Result<Recipe, Error> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = clean_text(name, 60);
    if !name.is_empty() {
        recipe.name = name;
    }
    std::fs::create_dir_all(dir)?;
    let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let filename = format!("recipe-{stamp:019}-{sequence:016x}-{}.lucent-recipe.json", std::process::id());
    recipe.write(&dir.join(filename))?;
    Ok(recipe)
}

pub fn file_dialog(owner: isize, lang: Lang, export: Option<Recipe>) -> Result<Option<FileResult>, Error> {
    if let Some(mut recipe) = export {
        let unnamed = recipe.name == ui(lang, "recipes.myDock");
        let stem = recipe.name.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "-");
        let stem = stem.trim_matches([' ', '.']);
        let filename = if unnamed || stem.is_empty() { FILENAME.into() } else { format!("lucent-{stem}.lucent-recipe.json") };
        let Some(path) = crate::overlay::pick_save(owner, ui(lang, "recipes.export"), &filename).map_err(Error::Io)? else {
            return Ok(None);
        };
        if unnamed && let Some(name) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| path.file_name().is_some_and(|n| n != FILENAME))
        {
            recipe.name = clean_text(name.strip_suffix(".lucent-recipe").unwrap_or(name), 60);
        }
        recipe.write(&path)?;
        Ok(Some(FileResult::Exported(path)))
    } else {
        let Some(path) = crate::overlay::pick_recipe(owner, ui(lang, "recipes.import")).map_err(Error::Io)? else {
            return Ok(None);
        };
        Ok(Some(FileResult::Imported(Recipe::read(&path)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_settings_field_has_a_recipe_decision() {
        // A new Settings field needs a portable validator or an explicit local-only decision.
        // Profiles carry machine configuration and app data separately.
        let local = [
            "legacyMode", "legacyBackup", "widgetOptions", "dynamicNotch", "notchLocked",
            "desktopDoubleClickIcons", "appAttentionFlash", "appAttentionStyle",
            "floatingDockAnchor", "dockSnap", "perMonitorMedia", "winKeyOpensSearch", "autoBalanceSearch",
            "monitor", "monitorPinned", "taskbarMode", "dockAllMonitors", "glassAllMonitors", "desktopFolderGrid",
            "desktopFolderSpacing", "desktopFolderSize", "lockBarSize", "gpuPreference",
            "macosWindowAnimation", "windowAnimationStyle", "hasCompletedSetup",
            "simulation", "doNotDisturb", "launchAtLogin", "settingsAlwaysOnTop", "ecoMode", "language",
            "gameMode", "appIcons", "captureVisible", "disabledModules", "appOrder", "winKeySearch",
            "winKeyMenu", "altTab", "altTabHover", "adminKeys", "trayPinned", "searchHotkey", "startButtonImagePath", "barsPerScreen", "customCss",
            "schema", "pomodoroFocusMinutes", "pomodoroBreakMinutes", "worldClocks", "automations", "providers", "prayer",
        ];
        let raw = serde_json::to_value(Settings::default()).unwrap();
        let raw = raw.as_object().unwrap();
        let portable = appearance(raw);
        for key in raw.keys() {
            assert_ne!(portable.contains_key(key), local.contains(&key.as_str()), "classify the setting {key} for recipes");
        }
        for key in local {
            assert!(raw.contains_key(key), "remove the obsolete local setting {key}");
        }
    }

    #[test]
    fn recipe_file_round_trip_keeps_the_look_and_widget_order() {
        let settings = Settings {
            size: "66/14".into(),
            theme: "old-cobalt".into(),
            adaptive_bar: true,
            icon_magnify_in_place: true,
            app_attention_style: "bounce".into(),
            notch_locked: true,
            dock_offset: 23.0,
            app_preview_controls: false,
            fullscreen_dwell_reveal: true,
            hide_on_fullscreen: false,
            show_lyrics: true,
            lyrics_placement: "dock".into(),
            lyrics_style: "bridge".into(),
            window_animation_speed: "smooth".into(),
            lyrics_outline: false,
            lyrics_outline_thickness: 2.5,
            start_button_windows_logo: true,
            volume_step: 20.0,
            start_button_image_path: Some("private-image.png".into()),
            custom_css: "private-css".into(),
            ..Settings::default()
        };
        let items = crate::widgets::layout(None, &[]);
        let export = Recipe::capture(Lang::En, &settings, &items).unwrap();
        let path = std::env::temp_dir().join(format!("lucent-recipe-test-{}.json", std::process::id()));
        export.write(&path).unwrap();
        export.write(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let imported = Recipe::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let file: Value = serde_json::from_slice(&bytes).unwrap();
        let bundle: lucent_core::storage::portable::PortableBundle = serde_json::from_slice(&bytes).unwrap();
        lucent_core::storage::portable::validate_bundle(&bundle).unwrap();
        assert_eq!(bundle.preset, Some(true));
        assert!(bundle.pinned_apps.is_none() && bundle.screen_settings.is_none());
        assert!(file["settings"].get("startButtonImagePath").is_none());
        assert!(file["settings"].get("customCss").is_none());
        assert_eq!(file["settings"]["iconMagnifyInPlace"], true);
        assert!(file["settings"].get("notchLocked").is_none());
        assert!(file["settings"].get("appAttentionStyle").is_none());
        assert_ne!(file["layout"][0]["instanceId"].as_str().unwrap(), items[0].instance);
        let mut current = Settings::default();
        imported.apply(&mut current).unwrap();
        assert_eq!(current.size, "66/14");
        assert_eq!(current.theme, "old-cobalt");
        assert_eq!(current.dock_offset, 23.0);
        assert!(current.adaptive_bar);
        assert!(current.icon_magnify_in_place);
        assert!(!current.notch_locked);
        assert_eq!(current.app_attention_style, "flash");
        assert!(!current.app_preview_controls);
        assert!(current.fullscreen_dwell_reveal);
        assert!(!current.hide_on_fullscreen);
        assert!(current.show_lyrics);
        assert_eq!(current.lyrics_placement, "dock");
        assert_eq!(current.lyrics_style, "bridge");
        assert_eq!(current.window_animation_speed, "smooth");
        assert!(!current.lyrics_outline);
        assert_eq!(current.lyrics_outline_thickness, 2.5);
        assert!(current.start_button_windows_logo);
        assert_eq!(current.volume_step, 20.0);
        let widgets = |items: &[Item]| items.iter().map(|i| (i.widget.clone(), i.span)).collect::<Vec<_>>();
        assert_eq!(widgets(&imported.items()), widgets(&items));
    }

    #[test]
    fn legacy_recipes_ignore_unrecognised_fields_and_widgets() {
        let old = br#"{
            "format":"winglass-recipe", "version":1, "name":"  Example\n  ",
            "settings":{"theme":"white", "glassFrostLevel":9, "clearMode":true, "lyricsStyle":"unknown",
                        "taskbarMode":"native", "captureVisible":true, "startButtonImagePath":"C:\\private.png"},
            "layout":[{"widgetId":"apps","span":"3x1"}, {"widgetId":"apps"},
                      {"widgetId":"unknown"}, {"widgetId":"clock","span":"invalid"}]
        }"#;
        let recipe = Recipe::parse(old).unwrap();
        assert_eq!(recipe.name, "Example");
        let mut current = Settings {
            taskbar_mode: "auto_hide".into(),
            capture_visible: false,
            app_preview_controls: false,
            fullscreen_dwell_reveal: true,
            lyrics_style: "reflection".into(),
            lyrics_outline_thickness: 2.5,
            ..Default::default()
        };
        let frost = current.glass_frost_level;
        recipe.apply(&mut current).unwrap();
        assert_eq!(current.theme, "frost");
        assert_eq!(current.glass_frost_level, frost);
        assert!(current.clear_mode);
        assert_eq!(current.taskbar_mode, "auto_hide");
        assert!(!current.capture_visible);
        assert!(!current.app_preview_controls);
        assert!(current.fullscreen_dwell_reveal);
        assert_eq!(current.lyrics_style, "reflection");
        assert_eq!(current.lyrics_outline_thickness, 2.5);
        assert!(current.start_button_image_path.is_none());
        let items = recipe.items();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].span, crate::widgets::Span::Auto);
        assert_eq!(items[1].widget, "clock");
    }

    #[test]
    fn named_local_recipes_can_be_loaded_and_exported_without_overwriting_each_other() {
        let stamp = chrono::Utc::now().timestamp_nanos_opt().unwrap();
        let dir = std::env::temp_dir().join(format!("lucent-saved-recipes-{}-{stamp}", std::process::id()));
        assert!(saved(&dir).unwrap().is_empty());
        let original = Recipe::capture(Lang::En, &Settings { theme: "cobalt".into(), ..Settings::default() }, &[]).unwrap();
        save_local(&dir, original.clone(), "  Evening dock  ").unwrap();
        save_local(&dir, original, "Evening dock").unwrap();

        let recipes = saved(&dir).unwrap();
        assert_eq!(recipes.len(), 2);
        for recipe in recipes {
            assert_eq!(recipe.display_name(Lang::En), "Evening dock");
            let file = Recipe::parse(&serde_json::to_vec(&recipe).unwrap()).unwrap();
            let mut current = Settings::default();
            file.apply(&mut current).unwrap();
            assert_eq!(current.theme, "cobalt");
            assert!(file.has_layout());
            assert!(file.items().is_empty());
        }
        for item in std::fs::read_dir(&dir).unwrap() {
            std::fs::remove_file(item.unwrap().path()).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn refuses_bad_files_and_keeps_appearance_only_imports_separate() {
        assert!(matches!(Recipe::parse(&vec![0; MAX_BYTES + 1]), Err(Error::Size)));
        assert!(matches!(Recipe::parse(b"{"), Err(Error::Json)));
        assert!(matches!(Recipe::parse(b"[]"), Err(Error::Format)));
        assert!(matches!(
            Recipe::parse(br#"{"format":"lucent-recipe","version":2}"#),
            Err(Error::Version)
        ));
        assert!(matches!(
            Recipe::parse(br#"{"format":"lucent-recipe","version":1,"settings":{"monitor":"private"},"layout":[{}]}"#),
            Err(Error::Empty)
        ));
        let looks = Recipe::parse(br#"{"format":"lucent-recipe","version":1,"settings":{"theme":"frost"},"layout":[]}"#).unwrap();
        assert!(!looks.has_layout());
        let empty = Recipe::capture(Lang::En, &Settings::default(), &[]).unwrap();
        assert!(Recipe::parse(&serde_json::to_vec(&empty).unwrap()).unwrap().has_layout());
    }
}
