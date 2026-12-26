# Changelog

What changed in each release of AuthCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/AuthCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.AuthCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.16 (2026-12-26)

Turning on the fingerprint asks for your password first now, so that nobody else can add a finger as a way in. The question goes away when the app locks. Read in the code and tried with a stand-in reader; a real finger was not tried.

## v1.0.15 (2026-12-25)

New: short vibrations on switches and tabs, and a firmer one for holding or copying a code, in the same places as on Android. They follow the phone's own feedback setting and AuthCtrl's own switch "Vibrate" for codes. Only the switches were tried on a phone, the others go by the code.

## v1.0.14 (2026-12-25)

Settings that can't be read are kept as a copy and told once; until you change it, codes are then hidden until you tap them, and AuthCtrl locks as soon as you leave. Security: when the count of wrong passwords can't be read, or can't be saved, the next wrong password means a wait at once. Your accounts aren't touched by any of this, and a vault file that can't be reached is never taken for no vault. "Forgot password?" says so when something couldn't be deleted. That last part and the unreachable vault were only tested automatically. Not tried: the fingerprint and the camera.

## v1.0.13 (2026-12-25)

The QR scanner's camera could stay on while the scanner was covered by another app or by the lock. It now goes off, and comes back on when you return. Nothing was saved or shown. Tried with a made-up picture instead of the phone's camera.

## v1.0.12 (2026-12-24)

Security: while AuthCtrl is locked, open menus and windows are hidden too, and when you switch to another app its window shows only its name.

## v1.0.11 (2026-12-24)

With the app lock on, opening a menu or drop-down no longer locks the app. The dialogs for changing the password, confirming it's you and opening an encrypted import file now stay open and say what is wrong. With the phone on its side the tabs at the bottom are visible again and long dialogs scroll. Text fields have a name for screen readers.

## v1.0.10 (2026-12-24)

When a fingerprint is right but the phone's keyring doesn't answer, or no longer has the key behind it, the lock screen now says so instead of "Couldn't unlock with your fingerprint". Your password always works. A new fingerprint key is only used once it is safely stored.

## v1.0.9 (2026-12-23)

With large text, the choices in Settings (like how often to ask for the password) and the explanations under them are no longer cut off.

## v1.0.8 (2026-12-22)

importing a list of links showed the start of every line that couldn't be read, and that could include the account's secret. The list now gives only the line's number and the reason, in your phone's language.

## v1.0.7 (2026-12-22)

The Codes page is drawn once a second instead of twice while it counts down. Errors from adding an icon pack say what is wrong in plain words, without technical codes.

## v1.0.6 (2026-12-22)

"Forgot password?" now also asks for the phone's own password before the vault is deleted, so someone who merely holds your unlocked phone can't wipe your codes. Tapping the tab you are on scrolls back to the top.

## v1.0.5 (2026-12-21)

The QR scanner always uses the main back camera (it sometimes opened the wide-angle one).

## v1.0.4 (2026-12-18)

AuthCtrl now locks whenever the phone's screen locks or the phone goes to sleep, and a faulty camera driver can no longer make the QR scanner read outside its picture. Messages appear above the tab bar.

## v1.0.3 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.2 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.1 (2026-12-15)

Fixes from a security review and testing on a real phone: the app lock checks one PIN at a time (also for Enter on a keyboard), plus app-specific fixes listed in the commits.

## v1.0.0 (2026-12-15)

First release.
