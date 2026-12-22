//! Bestanden kiezen: een padregel met *Bladeren…*, recente bestanden en *Openen*, plus
//! foutmeldingen in gewone taal.

use eframe::egui::{self, Ui};
use nachtwacht_core::settings::Settings;
use nachtwacht_i18n::tr;
use serde_json::{json, Value};
use std::path::Path;

pub const FITS: &[&str] = &["fits", "fit", "fts", "xisf"];
pub const IMAGES: &[&str] = &[
    "fits", "fit", "fts", "xisf", "jpg", "jpeg", "png", "tif", "tiff",
];
const MAX_RECENT: usize = 8;

/// Recente bestanden voor één scherm (nieuwste eerst).
pub fn recent(settings: &Settings, key: &str) -> Vec<String> {
    settings.data["recent"][key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// Zet `path` bovenaan de recente bestanden van `key` (alleen als het bestaat).
pub fn remember(settings: &mut Settings, key: &str, path: &str) {
    let path = clean(path);
    if path.is_empty() || !Path::new(&path).exists() {
        return;
    }
    let mut list = recent(settings, key);
    list.retain(|p| *p != path);
    list.insert(0, path);
    list.truncate(MAX_RECENT);
    let rec = settings.section_mut("recent");
    if !rec.is_object() {
        *rec = Value::Object(Default::default());
    }
    rec[key] = json!(list);
    let _ = settings.save();
}

/// Pad zonder aanhalingstekens en spaties eromheen (zoals Windows het kopieert).
pub fn clean(path: &str) -> String {
    path.trim().trim_matches('"').to_string()
}

fn start_dir(path: &str) -> Option<std::path::PathBuf> {
    let p = Path::new(path.trim());
    if p.is_dir() {
        return Some(p.to_path_buf());
    }
    p.parent().filter(|d| d.is_dir()).map(Path::to_path_buf)
}

/// Systeemvenster om een bestand te kiezen.
pub fn pick_file(current: &str, label: &str, exts: &[&str]) -> Option<String> {
    let mut d = rfd::FileDialog::new()
        .add_filter(label, exts)
        .add_filter(tr!("Alle bestanden"), &["*"]);
    if let Some(dir) = start_dir(current) {
        d = d.set_directory(dir);
    }
    d.pick_file().map(|f| f.display().to_string())
}

/// Systeemvenster om meerdere bestanden te kiezen.
pub fn pick_files(current: &str, label: &str, exts: &[&str]) -> Vec<String> {
    let mut d = rfd::FileDialog::new()
        .add_filter(label, exts)
        .add_filter(tr!("Alle bestanden"), &["*"]);
    if let Some(dir) = start_dir(current) {
        d = d.set_directory(dir);
    }
    d.pick_files()
        .unwrap_or_default()
        .iter()
        .map(|f| f.display().to_string())
        .collect()
}

/// Systeemvenster om een map te kiezen.
pub fn pick_folder(current: &str) -> Option<String> {
    let mut d = rfd::FileDialog::new();
    if let Some(dir) = start_dir(current) {
        d = d.set_directory(dir);
    }
    d.pick_folder().map(|f| f.display().to_string())
}

/// Gewone knop met de hoogte en afronding van het knoppenstelsel (zie `widgets::normal`).
fn normal_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(text)
        .min_size(egui::vec2(0.0, crate::widgets::BTN_H))
        .corner_radius(egui::CornerRadius::same(crate::widgets::RADIUS))
}

/// Padregel: tekstveld, *Bladeren…*, *Recent* en *Openen*. Geeft `true` als er nu geopend
/// moet worden; het pad staat dan in `path` en is aan de recente bestanden toegevoegd.
#[allow(clippy::too_many_arguments)]
pub fn file_bar(
    ui: &mut Ui,
    settings: &mut Settings,
    key: &str,
    path: &mut String,
    busy: bool,
    hint: &str,
    exts: &[&str],
    width: f32,
) -> bool {
    let mut open = false;
    let r = ui.add(
        egui::TextEdit::singleline(path)
            .hint_text(hint)
            .desired_width(width),
    );
    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        open = true;
    }
    if ui
        .add_enabled(!busy, normal_button(tr!("Bladeren…")))
        .on_hover_text(tr!("Kies een bestand met het venster van je systeem"))
        .clicked()
    {
        if let Some(f) = pick_file(path, tr!("Beelden"), exts) {
            *path = f;
            open = true;
        }
    }
    let list = recent(settings, key);
    ui.add_enabled_ui(!busy && !list.is_empty(), |ui| {
        ui.menu_button(tr!("Recent"), |ui| {
            for f in &list {
                let name = Path::new(f)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| f.clone());
                if ui.button(name).on_hover_text(f).clicked() {
                    *path = f.clone();
                    open = true;
                    ui.close();
                }
            }
        })
        .response
        .on_disabled_hover_text(tr!("Nog geen recente bestanden"));
    });
    if ui
        .add_enabled(
            !busy && !path.trim().is_empty(),
            normal_button(tr!("Openen")),
        )
        .clicked()
    {
        open = true;
    }
    if open {
        *path = clean(path);
        if path.is_empty() {
            return false;
        }
        remember(settings, key, path);
    }
    open
}

/// Een technische foutmelding omzetten naar iets wat je kunt begrijpen en oplossen.
/// `what` is waar het om ging, bv. "NINA" of "het weer".
pub fn friendly(what: &str, err: &str) -> String {
    let e = err.to_lowercase();
    let hint = if e.contains("refused") || e.contains("os error 111") || e.contains("10061") {
        tr!("er antwoordt niets op dat adres")
    } else if e.contains("timed out") || e.contains("timeout") {
        tr!("het duurde te lang voordat er antwoord kwam")
    } else if e.contains("dns")
        || e.contains("resolve")
        || e.contains("no such host")
        || e.contains("11001")
    {
        tr!("het adres is niet gevonden; is er internet?")
    } else if e.contains("proxy") || e.contains("403") {
        tr!("de verbinding werd geweigerd (proxy of firewall)")
    } else if e.contains("network is unreachable") || e.contains("os error 101") {
        tr!("er is geen netwerkverbinding")
    } else if e.contains("certificate") || e.contains("tls") {
        tr!("de beveiligde verbinding lukte niet; klopt de klok van de laptop?")
    } else if e.contains("no such file") || e.contains("os error 2") || e.contains("cannot find") {
        tr!("het bestand bestaat niet (meer)")
    } else if e.contains("permission") || e.contains("access is denied") {
        tr!("geen toegang tot het bestand")
    } else {
        return format!("{what}: {err}");
    };
    tr!("{what} lukte niet: {hint}.", what = what, hint = hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_errors() {
        assert_eq!(
            friendly(
                "Weer ophalen",
                "CONNECT proxy failed: proxy server responded 403/403"
            ),
            "Weer ophalen lukte niet: de verbinding werd geweigerd (proxy of firewall)."
        );
        assert!(friendly("NINA", "Connection refused (os error 111)").contains("antwoordt niets"));
        assert_eq!(friendly("X", "iets raars"), "X: iets raars");
    }

    #[test]
    fn recent_list() {
        let dir = std::env::temp_dir().join(format!("ng-recent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::load(dir.join("settings.json"));
        let a = dir.join("a.fits");
        let b = dir.join("b.fits");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        remember(&mut s, "beeld", &a.display().to_string());
        remember(&mut s, "beeld", &format!("\"{}\"", b.display()));
        remember(&mut s, "beeld", &a.display().to_string());
        remember(&mut s, "beeld", "/bestaat/niet.fits");
        assert_eq!(
            recent(&s, "beeld"),
            vec![a.display().to_string(), b.display().to_string()]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
