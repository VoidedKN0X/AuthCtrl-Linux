// SPDX-License-Identifier: GPL-3.0-only
//! The settings (AppSettings.kt): a JSON file in ~/.config/authctrl. No secrets here.

use std::cell::RefCell;
use std::rc::Rc;

use authcore::arrange::ListOrder;
use authcore::json::{self, J, JObj};

macro_rules! choice {
    ($(#[$m:meta])* $name:ident { $($v:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($v),+ }
        impl $name {
            #[allow(dead_code)]
            pub const ALL: &'static [$name] = &[$($name::$v),+];
            pub fn key(self) -> &'static str {
                match self { $($name::$v => $s),+ }
            }
            pub fn from_key(k: &str) -> Option<$name> {
                match k { $($s => Some($name::$v),)+ _ => None }
            }
        }
    };
}

choice!(
    /// How long AuthCtrl can be away before it locks.
    LockTimeout { Immediately = "IMMEDIATELY", Minute1 = "MINUTE_1", Minutes5 = "MINUTES_5", Minutes15 = "MINUTES_15", Hour1 = "HOUR_1", Restart = "RESTART" }
);

impl LockTimeout {
    /// Milliseconds; -1: only when the app restarts.
    pub fn millis(self) -> i64 {
        match self {
            LockTimeout::Immediately => 0,
            LockTimeout::Minute1 => 60_000,
            LockTimeout::Minutes5 => 5 * 60_000,
            LockTimeout::Minutes15 => 15 * 60_000,
            LockTimeout::Hour1 => 60 * 60_000,
            LockTimeout::Restart => -1,
        }
    }
}

choice!(
    /// How often the lock screen asks for the password instead of the fingerprint.
    PasswordReminder { Off = "OFF", Weekly = "WEEKLY", TwoWeeks = "TWO_WEEKS", Monthly = "MONTHLY" }
);

impl PasswordReminder {
    pub fn days(self) -> i64 {
        match self {
            PasswordReminder::Off => 0,
            PasswordReminder::Weekly => 7,
            PasswordReminder::TwoWeeks => 14,
            PasswordReminder::Monthly => 30,
        }
    }
}

choice!(
    /// How long a copied code stays on the clipboard.
    ClipboardClear { Never = "NEVER", Seconds15 = "SECONDS_15", Seconds30 = "SECONDS_30", Minute1 = "MINUTE_1", Minutes2 = "MINUTES_2" }
);

impl ClipboardClear {
    pub fn millis(self) -> u64 {
        match self {
            ClipboardClear::Never => 0,
            ClipboardClear::Seconds15 => 15_000,
            ClipboardClear::Seconds30 => 30_000,
            ClipboardClear::Minute1 => 60_000,
            ClipboardClear::Minutes2 => 120_000,
        }
    }
}

choice!(
    /// The order of the code list. Favourites are always on top.
    SortOrder { Custom = "CUSTOM", IssuerAz = "ISSUER_AZ", IssuerZa = "ISSUER_ZA", AccountAz = "ACCOUNT_AZ", AccountZa = "ACCOUNT_ZA", Usage = "USAGE", LastUsed = "LAST_USED" }
);

impl SortOrder {
    pub fn order(self) -> ListOrder {
        match self {
            SortOrder::Custom => ListOrder::Custom,
            SortOrder::IssuerAz => ListOrder::IssuerAz,
            SortOrder::IssuerZa => ListOrder::IssuerZa,
            SortOrder::AccountAz => ListOrder::AccountAz,
            SortOrder::AccountZa => ListOrder::AccountZa,
            SortOrder::Usage => ListOrder::Usage,
            SortOrder::LastUsed => ListOrder::LastUsed,
        }
    }
}

choice!(
    /// What tapping an account does (Aegis's "Copy" setting).
    CopyBehavior { Tap = "TAP", DoubleTap = "DOUBLE_TAP", Never = "NEVER" }
);

choice!(
    /// How long a tapped code stays visible with Tap to reveal.
    RevealTime { Seconds10 = "SECONDS_10", Seconds30 = "SECONDS_30", Minute1 = "MINUTE_1", Minutes2 = "MINUTES_2" }
);

impl RevealTime {
    pub fn millis(self) -> i64 {
        match self {
            RevealTime::Seconds10 => 10_000,
            RevealTime::Seconds30 => 30_000,
            RevealTime::Minute1 => 60_000,
            RevealTime::Minutes2 => 120_000,
        }
    }
}

choice!(
    /// When automatic backups are made.
    BackupWhen { EveryChange = "EVERY_CHANGE", Daily = "DAILY" }
);

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    // Appearance (the series' look)
    /// "system", "light", "dark" or "black".
    pub theme: String,
    /// "Colour from wallpaper": the phone's accent colour instead of AuthCtrl's amber.
    pub system_accent: bool,
    pub reduce_transparency: bool,
    // Privacy and security
    pub lock_timeout: LockTimeout,
    pub lock_on_screen_off: bool,
    pub password_reminder: PasswordReminder,
    // Codes
    pub tap_to_reveal: bool,
    pub show_next_code: bool,
    pub group_digits: bool,
    pub clipboard_clear: ClipboardClear,
    pub sort_order: SortOrder,
    pub copy_behavior: CopyBehavior,
    pub minimize_on_copy: bool,
    pub reveal_time: RevealTime,
    pub highlight_on_tap: bool,
    pub pause_focused: bool,
    pub haptics: bool,
    pub show_icons: bool,
    pub search_on_open: bool,
    pub suggest_icons: bool,
    // Reminders
    pub warn_time_sync: bool,
    pub backup_reminder: bool,
    pub unbacked_changes: bool,
    // Backups
    /// The folder picked for backups, or "" for none.
    pub backup_folder: String,
    pub auto_backup: bool,
    pub backup_when: BackupWhen,
    pub backups_kept: i64,
    /// Wall-clock milliseconds of the last good backup (0: never).
    pub last_backup_at: i64,
    pub last_backup_failed: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            theme: "system".into(),
            system_accent: true,
            reduce_transparency: false,
            lock_timeout: LockTimeout::Immediately,
            lock_on_screen_off: true,
            password_reminder: PasswordReminder::TwoWeeks,
            tap_to_reveal: false,
            show_next_code: false,
            group_digits: true,
            clipboard_clear: ClipboardClear::Seconds30,
            sort_order: SortOrder::Custom,
            copy_behavior: CopyBehavior::Tap,
            minimize_on_copy: false,
            reveal_time: RevealTime::Seconds30,
            highlight_on_tap: false,
            pause_focused: false,
            haptics: true,
            show_icons: true,
            search_on_open: false,
            suggest_icons: true,
            warn_time_sync: true,
            backup_reminder: true,
            unbacked_changes: false,
            backup_folder: String::new(),
            auto_backup: false,
            backup_when: BackupWhen::EveryChange,
            backups_kept: 10,
            last_backup_at: 0,
            last_backup_failed: false,
        }
    }
}

impl Prefs {
    fn to_json(&self, with_state: bool) -> JObj {
        let mut o = JObj::new()
            .with("theme", self.theme.as_str())
            .with("system_accent", self.system_accent)
            .with("reduce_transparency", self.reduce_transparency)
            .with("lock_timeout", self.lock_timeout.key())
            .with("lock_screen_off", self.lock_on_screen_off)
            .with("password_reminder", self.password_reminder.key())
            .with("tap_to_reveal", self.tap_to_reveal)
            .with("show_next", self.show_next_code)
            .with("group_digits", self.group_digits)
            .with("clipboard_clear", self.clipboard_clear.key())
            .with("sort_order", self.sort_order.key())
            .with("copy_behavior", self.copy_behavior.key())
            .with("minimize_on_copy", self.minimize_on_copy)
            .with("reveal_time", self.reveal_time.key())
            .with("highlight_on_tap", self.highlight_on_tap)
            .with("pause_focused", self.pause_focused)
            .with("haptics", self.haptics)
            .with("show_icons", self.show_icons)
            .with("search_on_open", self.search_on_open)
            .with("suggest_icons", self.suggest_icons)
            .with("warn_time_sync", self.warn_time_sync)
            .with("backup_reminder", self.backup_reminder)
            .with("auto_backup", self.auto_backup)
            .with("backup_when", self.backup_when.key())
            .with("backups_kept", self.backups_kept);
        if with_state {
            o = o
                .with("backup_folder", self.backup_folder.as_str())
                .with("last_backup_at", self.last_backup_at)
                .with("last_backup_failed", self.last_backup_failed)
                .with("unbacked_changes", self.unbacked_changes);
        }
        o
    }

    /// The saved values over the defaults; unknown or broken values keep the default.
    fn read(o: &JObj, base: Prefs) -> Prefs {
        let d = base;
        let b = |k: &str, v: bool| o.opt_bool(k).unwrap_or(v);
        let s = |k: &str| o.opt_str(k);
        Prefs {
            theme: s("theme").filter(|t| crate::theme::CHOICES.iter().any(|c| c.0 == t)).unwrap_or(d.theme),
            system_accent: b("system_accent", d.system_accent),
            reduce_transparency: b("reduce_transparency", d.reduce_transparency),
            lock_timeout: s("lock_timeout").and_then(|k| LockTimeout::from_key(&k)).unwrap_or(d.lock_timeout),
            lock_on_screen_off: b("lock_screen_off", d.lock_on_screen_off),
            password_reminder: s("password_reminder").and_then(|k| PasswordReminder::from_key(&k)).unwrap_or(d.password_reminder),
            tap_to_reveal: b("tap_to_reveal", d.tap_to_reveal),
            show_next_code: b("show_next", d.show_next_code),
            group_digits: b("group_digits", d.group_digits),
            clipboard_clear: s("clipboard_clear").and_then(|k| ClipboardClear::from_key(&k)).unwrap_or(d.clipboard_clear),
            sort_order: s("sort_order").and_then(|k| SortOrder::from_key(&k)).unwrap_or(d.sort_order),
            copy_behavior: s("copy_behavior").and_then(|k| CopyBehavior::from_key(&k)).unwrap_or(d.copy_behavior),
            minimize_on_copy: b("minimize_on_copy", d.minimize_on_copy),
            reveal_time: s("reveal_time").and_then(|k| RevealTime::from_key(&k)).unwrap_or(d.reveal_time),
            highlight_on_tap: b("highlight_on_tap", d.highlight_on_tap),
            pause_focused: b("pause_focused", d.pause_focused),
            haptics: b("haptics", d.haptics),
            show_icons: b("show_icons", d.show_icons),
            search_on_open: b("search_on_open", d.search_on_open),
            suggest_icons: b("suggest_icons", d.suggest_icons),
            warn_time_sync: b("warn_time_sync", d.warn_time_sync),
            backup_reminder: b("backup_reminder", d.backup_reminder),
            unbacked_changes: b("unbacked_changes", d.unbacked_changes),
            backup_folder: s("backup_folder").unwrap_or(d.backup_folder),
            auto_backup: b("auto_backup", d.auto_backup),
            backup_when: s("backup_when").and_then(|k| BackupWhen::from_key(&k)).unwrap_or(d.backup_when),
            backups_kept: o.opt_long("backups_kept").map(|n| n.clamp(1, 100)).unwrap_or(d.backups_kept),
            last_backup_at: o.opt_long("last_backup_at").unwrap_or(d.last_backup_at),
            last_backup_failed: b("last_backup_failed", d.last_backup_failed),
        }
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Prefs>>> = const { RefCell::new(None) };
}

fn path() -> std::path::PathBuf {
    super::config_dir().join("settings.json")
}

/// The settings (read once, then kept in memory); the defaults when the file can't be read.
pub fn get() -> Rc<Prefs> {
    if let Some(p) = CURRENT.with(|c| c.borrow().clone()) {
        return p;
    }
    let (p, new) = from_file(super::kept::read(&path()), &super::config_dir());
    if new {
        // At once: without a file, the next start would show the codes again.
        save(&p);
    }
    let p = Rc::new(p);
    CURRENT.with(|c| c.replace(Some(p.clone())));
    p
}

/// The settings of what was read, and whether they have to be saved. What hides something counts as on when it can't be
/// read; locking is at its strictest by default.
fn from_file(r: super::kept::Read, dir: &std::path::Path) -> (Prefs, bool) {
    use super::kept::Read;
    match r {
        Read::Good(o) => (Prefs::read(&o, Prefs::default()), false),
        // (With a copy kept, a full phone or a kill came between that copy and the new file.)
        Read::Missing if !super::kept::may_have_copy(dir, "settings.json") => (Prefs::default(), false),
        Read::Missing | Read::Damaged => (Prefs { tap_to_reveal: true, ..Prefs::default() }, true),
        Read::Untouchable => (Prefs { tap_to_reveal: true, ..Prefs::default() }, false),
    }
}

fn save(p: &Prefs) {
    let text = json::write(&J::Obj(p.to_json(true)), 2);
    // If the phone's storage fails, the change stays in memory only, as on Android; it is said.
    if !super::kept::save(&path(), text.as_bytes()) {
        gtk::glib::idle_add_once(|| {
            if super::vault::is_open() {
                crate::ui::window::toast(crate::i18n::t("Couldn't save. Is the phone's storage full?"));
            }
        });
    }
}

/// Changes the settings and saves them; screens showing them hear about it.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Rc<Prefs> {
    let mut p = (*get()).clone();
    f(&mut p);
    save(&p);
    let p = Rc::new(p);
    CURRENT.with(|c| c.replace(Some(p.clone())));
    crate::ui::window::changed(crate::ui::window::Changed::Prefs);
    p
}

/// Back to the defaults (after the vault was reset). False: something of what they were is still there.
pub fn reset() -> bool {
    let all = super::kept::forget(&super::config_dir(), "settings.json");
    CURRENT.with(|c| c.replace(None));
    crate::ui::window::changed(crate::ui::window::Changed::Prefs);
    all
}

/// Settings backup: the settings as JSON (not the backup folder or backup state, never the vault).
pub fn export() -> String {
    let o = JObj::new().with("app", "AuthCtrl").with("version", 1).with("settings", get().to_json(false));
    json::write(&J::Obj(o), 2)
}

/// Restores a settings backup; returns the settings now in use.
pub fn import(text: &str) -> Result<Rc<Prefs>, String> {
    let bad = || crate::i18n::t("This isn't an AuthCtrl settings backup.").to_string();
    let o = json::parse_object(text).map_err(|_| bad())?;
    if o.opt_str("app").as_deref() != Some("AuthCtrl") {
        return Err(bad());
    }
    let s = o.opt_obj("settings").ok_or_else(bad)?;
    let cur = (*get()).clone();
    let mut p = Prefs::read(s, cur.clone());
    // What belongs to this phone stays.
    p.backup_folder = cur.backup_folder;
    p.last_backup_at = cur.last_backup_at;
    p.last_backup_failed = cur.last_backup_failed;
    p.unbacked_changes = cur.unbacked_changes;
    Ok(update(|x| *x = p))
}

#[cfg(test)]
mod tests {
    use super::super::kept::{self, Read};
    use super::*;

    #[test]
    fn codes_are_hidden_when_the_settings_cant_be_read() {
        let d = kept::tests::dir("prefs");
        let (p, new) = from_file(Read::Damaged, &d);
        assert!(p.tap_to_reveal && new);
        assert!(p.lock_timeout == LockTimeout::Immediately && p.lock_on_screen_off);
        // What is saved then says the same at the next start.
        let (again, new) = from_file(Read::Good(p.to_json(true)), &d);
        assert!(again == p && !new);
        let (p, new) = from_file(Read::Untouchable, &d);
        assert!(p.tap_to_reveal && !new);
        assert!(!from_file(Read::Good(Prefs::default().to_json(true)), &d).0.tap_to_reveal);

        // No file: a first start, unless a copy was kept or the folder can't be looked into.
        let first = (Prefs::default(), false);
        assert!(from_file(Read::Missing, &d.join("not-there")) == first && from_file(Read::Missing, &d) == first);
        kept::tests::mode(&d, 0o300);
        let (p, new) = from_file(Read::Missing, &d);
        kept::tests::mode(&d, 0o700);
        assert!(p.tap_to_reveal && new);
        std::fs::write(d.join("settings.json"), "{\"th").unwrap();
        assert!(matches!(kept::read(&d.join("settings.json")), Read::Damaged));
        let (p, new) = from_file(kept::read(&d.join("settings.json")), &d);
        assert!(p.tap_to_reveal && new);
        assert!(kept::forget(&d, "settings.json") && from_file(Read::Missing, &d) == first);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
