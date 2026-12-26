// SPDX-License-Identifier: GPL-3.0-only
//! Fingerprints through fprintd (net.reactivated.Fprint on the system bus), the Linux stand-in for
//! Android's BiometricPrompt, as in every Ctrl app.

use gtk::prelude::*;
use gtk::{gio, glib};

fn call(conn: &gio::DBusConnection, path: &str, iface: &str, method: &str, args: Option<&glib::Variant>) -> impl std::future::Future<Output = Result<glib::Variant, glib::Error>> {
    conn.call_future(Some("net.reactivated.Fprint"), path, iface, method, args, None, gio::DBusCallFlags::NONE, 5000)
}

async fn device() -> Option<(gio::DBusConnection, String)> {
    let conn = gio::bus_get_future(gio::BusType::System).await.ok()?;
    let dev = call(&conn, "/net/reactivated/Fprint/Manager", "net.reactivated.Fprint.Manager", "GetDefaultDevice", None).await.ok()?;
    let (path,) = dev.get::<(glib::variant::ObjectPath,)>()?;
    Some((conn, path.as_str().to_string()))
}

/// The fingers enrolled for you (sorted, comma-separated); None without fprintd or a reader.
pub async fn fingers() -> Option<String> {
    let (conn, path) = device().await?;
    let user = glib::user_name().to_string_lossy().to_string();
    let v = call(&conn, &path, "net.reactivated.Fprint.Device", "ListEnrolledFingers", Some(&(user,).to_variant())).await.ok();
    let mut list: Vec<String> = v.and_then(|v| v.get::<(Vec<String>,)>()).map(|(l,)| l).unwrap_or_default();
    list.sort();
    Some(list.join(","))
}

/// A reader with at least one enrolled finger (Android: a strong biometric is set up).
pub async fn available() -> bool {
    fingers().await.is_some_and(|f| !f.is_empty())
}

/// One fingerprint check: true on a match. Gives up after 30 s.
pub async fn verify() -> bool {
    verify_while(|| true).await
}

/// The same, given up when `still` says no: the reader is stopped and free again.
pub async fn verify_while(still: impl Fn() -> bool) -> bool {
    let Some((conn, path)) = device().await else { return false };
    let iface = "net.reactivated.Fprint.Device";
    let user = glib::user_name().to_string_lossy().to_string();
    if call(&conn, &path, iface, "Claim", Some(&(user,).to_variant())).await.is_err() {
        return false;
    }
    let (tx, rx) = async_channel::bounded::<bool>(1);
    #[allow(deprecated)]
    let sub = conn.signal_subscribe(Some("net.reactivated.Fprint"), Some(iface), Some("VerifyStatus"), Some(&path), None, gio::DBusSignalFlags::NONE, move |_, _, _, _, _, params| {
        if let Some((result, done)) = params.get::<(String, bool)>()
            && (done || result == "verify-match") {
                let _ = tx.try_send(result == "verify-match");
            }
    });
    let started = call(&conn, &path, iface, "VerifyStart", Some(&("any",).to_variant())).await.is_ok();
    let ok = started && {
        let mut ok = false;
        // (30 seconds.)
        for _ in 0..150 {
            if let Ok(r) = glib::future_with_timeout(std::time::Duration::from_millis(200), rx.recv()).await {
                ok = r == Ok(true);
                break;
            }
            if !still() {
                break;
            }
        }
        ok && still()
    };
    #[allow(deprecated)]
    conn.signal_unsubscribe(sub);
    let _ = call(&conn, &path, iface, "VerifyStop", None).await;
    let _ = call(&conn, &path, iface, "Release", None).await;
    ok
}
