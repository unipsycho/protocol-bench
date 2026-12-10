//! Project templates: ready-made projects (`templates/*.json`) that File › New from template
//! copies into the user's projects folder and opens. On the very first start the templates are
//! copied there too and one is opened, so a new install shows something working straight away.
//!
//! Templates are looked up, first match by file name wins, in
//! * `<program folder>/templates` — installed with the program (and kept current by updates),
//! * `<config folder>/templates` — the user's own,
//! * `<repo>/templates` — development builds run from `target/`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The template opened on first start.
pub const STARTER: &str = "generator-plant.json";
/// Shown first in the menu, in this order; any others follow by name.
const ORDER: [&str; 3] = ["generator-plant.json", "modbus-loopback.json", "can-loopback.json"];
/// Written once the first-start copy has run (or was skipped for an existing user).
const SEEDED_MARKER: &str = "templates-seeded";

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub path: PathBuf,
    pub file_name: String,
    pub name: String,
    pub description: String,
}

/// Folders searched for templates, in priority order (existing ones only).
pub fn template_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| std::fs::canonicalize(e).ok()).and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs.push(exe_dir.join("templates"));
    }
    if let Some(cfg) = pb_ipc::config_dir() {
        dirs.push(cfg.join("templates"));
    }
    dirs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../templates"));
    dirs.retain(|d| d.is_dir());
    dirs
}

/// Templates found in `dirs` (first file name wins), in menu order.
pub fn list_in(dirs: &[PathBuf]) -> Vec<Template> {
    let mut out: Vec<Template> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json")).collect();
        paths.sort();
        for path in paths {
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if out.iter().any(|t| t.file_name == file_name) {
                continue;
            }
            if let Some(t) = read_template(&path, &file_name) {
                out.push(t);
            }
        }
    }
    let rank = |t: &Template| ORDER.iter().position(|o| *o == t.file_name).unwrap_or(ORDER.len());
    out.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

fn read_template(path: &Path, file_name: &str) -> Option<Template> {
    #[derive(serde::Deserialize, Default)]
    struct Head {
        #[serde(default)]
        settings: HeadSettings,
    }
    #[derive(serde::Deserialize, Default)]
    struct HeadSettings {
        #[serde(default)]
        name: String,
        #[serde(default)]
        description: String,
    }
    let text = std::fs::read_to_string(path).ok()?;
    let head: Head = serde_json::from_str(&text).ok()?;
    let name = if head.settings.name.trim().is_empty() {
        file_name.trim_end_matches(".json").replace(['-', '_'], " ")
    } else {
        head.settings.name
    };
    Some(Template { path: path.to_path_buf(), file_name: file_name.to_string(), name, description: head.settings.description })
}

/// [`list_in`] over [`template_dirs`], cached for a few seconds (the File menu asks every frame).
pub fn list() -> Vec<Template> {
    static CACHE: Mutex<Option<(Instant, Vec<Template>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, list)) = cache.as_ref() {
        if at.elapsed() < Duration::from_secs(3) {
            return list.clone();
        }
    }
    let list = list_in(&template_dirs());
    *cache = Some((Instant::now(), list.clone()));
    list
}

/// Where new projects go: `<Documents>/Protocol Bench` (`~/Documents` when the desktop names
/// no Documents folder).
pub fn projects_dir() -> Option<PathBuf> {
    let dirs = directories::UserDirs::new()?;
    let base = dirs.document_dir().map(Path::to_path_buf).unwrap_or_else(|| dirs.home_dir().join("Documents"));
    Some(base.join("Protocol Bench"))
}

/// `dir/<file_name>`, or `dir/<stem>-2.json`, `-3`… when that is taken.
fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let stem = file_name.trim_end_matches(".json");
    (2..)
        .map(|n| dir.join(format!("{stem}-{n}.json")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Copy a template into `dir` under a free name; returns the new project's path.
pub fn create_from(template: &Template, dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dest = unique_path(dir, &template.file_name);
    std::fs::copy(&template.path, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(dest)
}

/// First start: copy every template into `dest` (names already there are left alone) and return
/// the starter project to open. Nothing happens for an existing user (`has_history`) or once
/// `marker` exists; the marker is written either way, so this runs at most once.
pub fn seed_once(templates: &[Template], dest: &Path, marker: &Path, has_history: bool) -> Option<PathBuf> {
    if marker.exists() {
        return None;
    }
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(marker, "templates copied to the projects folder on first start\n");
    if has_history || templates.is_empty() {
        return None;
    }
    std::fs::create_dir_all(dest).ok()?;
    for t in templates {
        let target = dest.join(&t.file_name);
        if !target.exists() {
            let _ = std::fs::copy(&t.path, &target);
        }
    }
    let starter = templates.iter().find(|t| t.file_name == STARTER).unwrap_or(&templates[0]);
    Some(dest.join(&starter.file_name)).filter(|p| p.is_file())
}

/// [`seed_once`] with the real folders. `has_history` = the user has opened projects before.
pub fn first_start_project(has_history: bool) -> Option<PathBuf> {
    if std::env::var_os("PB_NO_TEMPLATE_SEED").is_some() {
        return None;
    }
    let marker = pb_ipc::config_dir()?.join(SEEDED_MARKER);
    let dest = projects_dir()?;
    seed_once(&list(), &dest, &marker, has_history)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pb-templates-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(dir: &Path, name: &str, title: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), format!(r#"{{"settings":{{"name":"{title}","description":"about {title}"}}}}"#)).unwrap();
    }

    #[test]
    fn lists_in_menu_order_and_first_folder_wins() {
        let root = scratch("list");
        let (a, b) = (root.join("installed"), root.join("user"));
        write(&a, "can-loopback.json", "CAN loopback");
        write(&a, "generator-plant.json", "Generator plant");
        write(&b, "generator-plant.json", "My override");
        write(&b, "aaa-mine.json", "Zebra");
        std::fs::write(b.join("notes.txt"), "x").unwrap();
        std::fs::write(b.join("broken.json"), "{not json").unwrap();
        let list = list_in(&[a.clone(), b.clone()]);
        let names: Vec<&str> = list.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Generator plant", "CAN loopback", "Zebra"]);
        assert_eq!(list[0].path, a.join("generator-plant.json"));
        assert_eq!(list[0].description, "about Generator plant");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_from_never_overwrites() {
        let root = scratch("create");
        write(&root.join("t"), "modbus-loopback.json", "Modbus loopback");
        let t = list_in(&[root.join("t")]).remove(0);
        let dest = root.join("projects");
        let first = create_from(&t, &dest).unwrap();
        let second = create_from(&t, &dest).unwrap();
        assert_eq!(first, dest.join("modbus-loopback.json"));
        assert_eq!(second, dest.join("modbus-loopback-2.json"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn seeds_once_for_new_users_only() {
        let root = scratch("seed");
        write(&root.join("t"), "can-loopback.json", "CAN loopback");
        write(&root.join("t"), "generator-plant.json", "Generator plant");
        let list = list_in(&[root.join("t")]);
        let dest = root.join("projects");
        // An edited copy already in the projects folder is kept.
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("can-loopback.json"), "mine").unwrap();
        let marker = root.join("cfg/templates-seeded");
        let opened = seed_once(&list, &dest, &marker, false).unwrap();
        assert_eq!(opened, dest.join("generator-plant.json"));
        assert_eq!(std::fs::read_to_string(dest.join("can-loopback.json")).unwrap(), "mine");
        assert!(marker.exists());
        assert_eq!(seed_once(&list, &dest, &marker, false), None, "runs once");

        // Existing user: nothing copied, but the marker still stops later attempts.
        let dest2 = root.join("projects2");
        let marker2 = root.join("cfg2/templates-seeded");
        assert_eq!(seed_once(&list, &dest2, &marker2, true), None);
        assert!(!dest2.exists() && marker2.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The repo's own templates folder lists every shipped template with a name and description.
    #[test]
    fn repo_templates_list() {
        let list = list_in(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("../templates")]);
        let files: Vec<&str> = list.iter().map(|t| t.file_name.as_str()).collect();
        assert_eq!(files, ORDER);
        assert!(list.iter().all(|t| !t.name.is_empty() && !t.description.is_empty()));
    }
}
