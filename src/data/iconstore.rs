// SPDX-License-Identifier: GPL-3.0-only
//! Icon packs installed in AuthCtrl (IconPackStore.kt), unpacked into
//! ~/.local/share/authctrl/icons/<pack uuid>/<version>/. A picture picked from a pack is copied
//! into the account itself (as Aegis does), so removing a pack never changes accounts.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::gio;

use authcore::iconpacks::{self, Pack, PackIcon};
use authcore::otp::EntryIcon;

#[derive(Clone)]
pub struct Installed {
    pub pack: Rc<Pack>,
    pub dir: PathBuf,
}

thread_local! {
    static PACKS: RefCell<Vec<Installed>> = const { RefCell::new(Vec::new()) };
}

fn base_dir() -> PathBuf {
    super::data_dir().join("icons")
}

fn set(list: Vec<(Pack, PathBuf)>) {
    PACKS.with(|p| p.replace(list.into_iter().map(|(pack, dir)| Installed { pack: Rc::new(pack), dir }).collect()));
    crate::ui::window::changed(crate::ui::window::Changed::IconPacks);
}

pub fn packs() -> Vec<Installed> {
    PACKS.with(|p| p.borrow().clone())
}

/// Reads the installed packs (once at start, on a worker thread).
pub async fn load() {
    let base = base_dir();
    if let Ok(list) = gio::spawn_blocking(move || iconpacks::installed(&base)).await {
        set(list);
    }
}

/// Installs the pack in [file]; an error with a reason when it can't be used.
pub async fn install(file: PathBuf) -> Result<Rc<Pack>, String> {
    let base = base_dir();
    let r = gio::spawn_blocking(move || -> Result<(Pack, Vec<(Pack, PathBuf)>), String> {
        let size = std::fs::metadata(&file).map_err(|e| e.to_string())?.len();
        if size > iconpacks::MAX_ZIP_BYTES {
            return Err("The icon pack is too big".into());
        }
        let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
        let (pack, _) = iconpacks::install(&bytes, &base).map_err(|e| e.0)?;
        Ok((pack, iconpacks::installed(&base)))
    })
    .await
    .map_err(|_| "?".to_string())?;
    let (pack, list) = r?;
    set(list);
    Ok(Rc::new(pack))
}

pub async fn remove(uuid: String) {
    let base = base_dir();
    let list = gio::spawn_blocking(move || {
        // Only a pack's own folder (a UUID) inside the icon folder.
        if uuid.len() == 36 && uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            let _ = std::fs::remove_dir_all(base.join(&uuid));
        }
        iconpacks::installed(&base)
    })
    .await;
    if let Ok(list) = list {
        set(list);
    }
}

/// Icons suggested for [issuer] in every installed pack, best first (Aegis's matching rule).
pub fn suggestions(issuer: &str) -> Vec<(Installed, PackIcon)> {
    let mut out = Vec::new();
    for p in packs() {
        for icon in iconpacks::suggest(&p.pack.icons, issuer) {
            out.push((p.clone(), icon.clone()));
        }
    }
    out
}

/// Icons whose name or issuer contains [query], at most [limit].
pub fn search(query: &str, limit: usize) -> Vec<(Installed, PackIcon)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for p in packs() {
        for icon in &p.pack.icons {
            if icon.name.to_lowercase().contains(&q) || icon.issuers.iter().any(|i| i.to_lowercase().contains(&q)) {
                out.push((p.clone(), icon.clone()));
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}

/// The picture for an account from [icon] (its bytes as they are in the pack, as Aegis stores them).
pub fn entry_icon(dir: &std::path::Path, icon: &PackIcon) -> Option<EntryIcon> {
    let file = iconpacks::icon_file(dir, icon)?;
    let mime = icon.mime()?;
    let bytes = std::fs::read(file).ok()?;
    if bytes.len() > iconpacks::MAX_ICON_BYTES || !iconpacks::looks_like(mime, &bytes) {
        return None;
    }
    Some(iconpacks::entry_icon(&bytes, mime))
}

/// The best suggestion for each of [issuers], read on a worker thread (None where there's none).
pub async fn first_suggestions(issuers: Vec<String>) -> Vec<Option<EntryIcon>> {
    let candidates: Vec<Vec<(PathBuf, PackIcon)>> = issuers.iter().map(|i| suggestions(i).into_iter().map(|(p, icon)| (p.dir, icon)).collect()).collect();
    gio::spawn_blocking(move || candidates.into_iter().map(|list| list.iter().find_map(|(d, icon)| entry_icon(d, icon))).collect()).await.unwrap_or_default()
}
