// SPDX-License-Identifier: GPL-3.0-only
//! Translations: English, Dutch, French and German, following the phone's language. The tables are
//! compiled in (data/i18n/*.json, built by scripts/i18n.py from data/i18n/manual-*.json).

use std::collections::HashMap;
use std::sync::OnceLock;

static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();

pub fn language() -> &'static str {
    for name in gtk::glib::language_names() {
        let n = name.as_str();
        for l in ["nl", "fr", "de"] {
            if n == l || n.starts_with(&format!("{l}_")) {
                return l;
            }
        }
        if n.starts_with("en") || n == "C" {
            return "en";
        }
    }
    "en"
}

fn table() -> &'static HashMap<&'static str, &'static str> {
    TABLE.get_or_init(|| {
        let src = match language() {
            "nl" => include_str!("../data/i18n/nl.json"),
            "fr" => include_str!("../data/i18n/fr.json"),
            "de" => include_str!("../data/i18n/de.json"),
            _ => "{}",
        };
        let map = authcore::json::parse_object(src).unwrap_or_default();
        map.fields.into_iter().filter_map(|(k, v)| v.as_str().map(|s| (&*Box::leak(k.into_boxed_str()), &*Box::leak(s.to_string().into_boxed_str())))).collect()
    })
}

/// The text in the phone's language.
pub fn t(s: &'static str) -> &'static str {
    table().get(s).copied().unwrap_or(s)
}

/// The translation of a text that isn't known when building (a reason from [crate::core]), if there is one.
pub fn lookup(s: &str) -> Option<&'static str> {
    table().get(s).copied()
}

/// A translated sentence with values: `{name}` placeholders, filled by name.
pub fn f(template: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = t(template).to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), &value.to_string());
    }
    out
}

/// One or many: `{n}` is the number (French counts 0 and 1 as singular).
pub fn plural(n: i64, one: &'static str, other: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let single = if language() == "fr" { n == 0 || n == 1 } else { n == 1 };
    let mut a: Vec<(&str, &dyn std::fmt::Display)> = vec![("n", &n)];
    a.extend_from_slice(args);
    f(if single { one } else { other }, &a)
}

/// "Last backup 5 minutes ago": how long ago [ms] (wall clock) was, like Android's
/// DateUtils.getRelativeTimeSpanString with minutes as the smallest step.
pub fn ago(ms: i64, now: i64) -> String {
    let d = (now - ms).max(0) / 1000;
    if d < 60 {
        return t("just now").to_string();
    }
    if d < 3600 {
        return plural(d / 60, "{n} minute ago", "{n} minutes ago", &[]);
    }
    if d < 86_400 {
        return plural(d / 3600, "{n} hour ago", "{n} hours ago", &[]);
    }
    if d < 7 * 86_400 {
        return plural(d / 86_400, "{n} day ago", "{n} days ago", &[]);
    }
    gtk::glib::DateTime::from_unix_local(ms / 1000).ok().map(|dt| format_date(&dt, "%e %b %Y")).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// A date in the phone's language: GLib's %a, %A, %b, %B and %x come from the C library, which on
/// postmarketOS (musl) only knows English, so the names (and %x's order) come from here.
pub fn format_date(d: &gtk::glib::DateTime, fmt: &str) -> String {
    const DAYS: [[&str; 7]; 4] = [
        ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
        ["maandag", "dinsdag", "woensdag", "donderdag", "vrijdag", "zaterdag", "zondag"],
        ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"],
        ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"],
    ];
    const DAYS_SHORT: [[&str; 7]; 4] = [
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        ["ma", "di", "wo", "do", "vr", "za", "zo"],
        ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."],
        ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."],
    ];
    const MONTHS: [[&str; 12]; 4] = [
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
        ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"],
        ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
        ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"],
    ];
    const MONTHS_SHORT: [[&str; 12]; 4] = [
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
        ["jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
        ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."],
        ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez."],
    ];
    const NUMERIC: [&str; 4] = ["%d/%m/%Y", "%d-%m-%Y", "%d/%m/%Y", "%d.%m.%Y"];
    let l = match language() {
        "nl" => 1,
        "fr" => 2,
        "de" => 3,
        _ => 0,
    };
    let wd = (d.day_of_week().clamp(1, 7) - 1) as usize;
    let mo = (d.month().clamp(1, 12) - 1) as usize;
    let mut out = String::new();
    let mut rest = fmt;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        // GLib's modifiers (%-d, %_H, %Ob, …) go with the conversion after them.
        let mut spec_len = rest[i + 1..].chars().next().map(char::len_utf8).unwrap_or(0);
        if rest[i + 1..].starts_with(['-', '_', '0', 'O', 'E']) {
            spec_len += rest[i + 2..].chars().next().map(char::len_utf8).unwrap_or(0);
        }
        let full = &rest[i + 1..i + 1 + spec_len];
        let spec = full.chars().last();
        let name = match spec {
            Some('a') => Some(DAYS_SHORT[l][wd]),
            Some('A') => Some(DAYS[l][wd]),
            Some('b') => Some(MONTHS_SHORT[l][mo]),
            Some('B') => Some(MONTHS[l][mo]),
            _ => None,
        };
        match (name, spec) {
            (Some(n), _) => out.push_str(n),
            // GLib pads %e with a figure space (U+2007), which shows as a wide gap.
            (None, Some('e')) if full == "e" => out.push_str(&d.day_of_month().to_string()),
            (None, Some('x')) => out.push_str(&d.format(NUMERIC[l]).map(|s| s.to_string()).unwrap_or_default()),
            (None, Some(_)) => out.push_str(&d.format(&format!("%{full}")).map(|s| s.to_string()).unwrap_or_default()),
            (None, None) => out.push('%'),
        }
        rest = &rest[i + 1 + spec_len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod date_tests {
    #[test]
    fn formats_dates() {
        let d = gtk::glib::DateTime::from_utc(2026, 12, 14, 9, 5, 0.0).unwrap();
        // English (tests run without a translation table): names from the table, the rest from GLib.
        assert_eq!(super::format_date(&d, "%a %-d %b %Y, %H:%M"), "Mon 14 Dec 2026, 09:05");
        assert_eq!(super::format_date(&d, "%A %e %B"), "Monday 14 December");
        assert_eq!(super::format_date(&d, "%x"), "14/12/2026");
        assert_eq!(super::format_date(&d, "100%"), "100%");
    }
}
