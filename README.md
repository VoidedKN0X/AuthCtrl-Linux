# AuthCtrl for Linux phones

**An offline two-factor authenticator: your sign-in codes in an encrypted vault that never leaves your phone.**

AuthCtrl makes the six-digit codes websites ask for when you sign in with two-factor authentication (2FA). Scan the QR code a site shows, and AuthCtrl keeps the account in a vault encrypted with your password, with optional fingerprint unlock. It never goes online, backs up to a folder you choose, and reads and writes the same vault format as [Aegis](https://github.com/beemdevelopment/Aegis), so you can move between AuthCtrl (Linux or Android), Aegis and back whenever you like.

A native Rust + GTK4/libadwaita app for postmarketOS / Alpine with Phosh, built and tested on the Fairphone 6: the Linux version of the Android app [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) 0.2.0, with the same features, wording and Ctrl Tonal look (AuthCtrl's colour is amber). Part of the VKNXWorks Ctrl series.

AuthCtrl is an independent app; it is not affiliated with or endorsed by Aegis Authenticator or Beem Development.

## Features

- **Works fully offline.** AuthCtrl has no network code at all and never goes online. Your secrets stay on the phone, encrypted.
- **Every common code type:** TOTP (time-based; SHA-1, SHA-256 or SHA-512, 6 to 8 digits, any period), HOTP (counter-based, with a button for the next code), Steam Guard, Yandex Key and mOTP.
- **The code list:** service, account, the current code with a countdown ring, tap to copy (or double-tap, or only from the menu). Search (service, account, note or group), groups (and a "No group" filter), favourites on top, seven sort orders including **most used** and **recently used**, or your own order: **drag to reorder**, or Move up and Move down. Optional: **tap to reveal** (codes show as dots until tapped, for 10 seconds to 2 minutes), **show the next code**, codes split in two (`123 456`), **highlight** the tapped account, **pause** the tapped code, **leave after copying**.
- **Copying is careful:** copied codes are marked as secret for clipboard managers (`x-kde-passwordManagerHint`, which clipboard histories skip) and cleared from the clipboard after 30 seconds (or the time you choose), only if the clipboard still holds AuthCtrl's code.
- **Add accounts** by scanning a QR code with the camera, from a screenshot or photo, by typing the secret in, or by opening an `otpauth://` link. Every scanned account is shown for you to check before it's saved.
- **Import** from **Aegis** (plain and encrypted), **2FAS** (`.2fas`, plain and encrypted, with its groups), **andOTP** (plain and encrypted, tags become groups), **FreeOTP** (encrypted FreeOTP 2 backups and FreeOTP 1's `tokens.xml`), **FreeOTP+**, **Bitwarden** (unencrypted JSON or CSV; folders become groups), **Proton Authenticator** (plain and encrypted), **Stratum / Authenticator Pro** (plain and encrypted backups; categories become groups), **Ente Auth** (plain export; tags become groups) and **Google Authenticator** (its "Transfer accounts" QR codes), plus text files with `otpauth://` links. Accounts you already have start unticked.
- **Encrypted vault:** AES-256-GCM, unlocked with your password and optionally your fingerprint. Details under [Security](#security).
- **Automatic encrypted backups** to a folder you pick: after every change or once a day, keeping the last 10 (or 3 to 50). Each backup is a complete vault in the Aegis format, read back and checked after it's written. **Check a backup** tells whether a backup file opens and what's in it, without importing. A reminder shows when backups are off and changes aren't backed up yet.
- **Export** an encrypted file, or (after a clear warning and your password) a plain file or a list of `otpauth://` links. **Show as QR code** moves one account, or all of them, to another phone. **Export to Google Authenticator** shows its transfer QR codes, 10 accounts per code.
- **Edit and delete:** service, account, secret, type and settings, groups, favourite and a note. Delete means deleted: there is no bin.
- **Pictures and icon packs:** add icon packs in Aegis's format (for example [aegis-icons](https://github.com/aegis-icons/aegis-icons), a ZIP file you download yourself) and AuthCtrl suggests a picture for each account by its service name; or pick a picture from your files. Pictures are stored the way Aegis stores them, so they survive a trip to Aegis and back. Without a picture, an account shows its first letter on a coloured tile.
- **Clock warning:** a note when the phone doesn't set its time automatically (network time is off), because codes depend on the exact time, with a button to the phone's date and time settings.
- **Locking:** as soon as you leave AuthCtrl (or after 1, 5 or 15 minutes, 1 hour, or only on restart), and when the phone's screen locks. The lock screen asks for the password instead of the fingerprint every two weeks (or weekly, monthly, never) so you don't forget it.
- **Series features:** theme (System, Light, Dark, Black), colour from wallpaper (the phone's accent colour, on by default), reduce transparency, settings backup and restore (a JSON file with the settings only, never your accounts), the You page, a "Scan a QR code" action on the app's icon, and AuthCtrl as the app for `otpauth://` links (Settings).
- **English, Dutch, French and German**, following the phone's language.

## Getting started

1. **Choose a password** of at least 8 characters, and turn on fingerprint unlock if your phone has a fingerprint set up. **Write the password down somewhere safe: it can't be recovered.**
2. **Moving from another app?** On the **Vault** tab, tap **Import from a file** and pick the export of Aegis, 2FAS, andOTP, FreeOTP, FreeOTP+, Bitwarden, Proton Authenticator, Stratum or Ente Auth, or **Scan a Google Authenticator export**. AuthCtrl for Android's backups and exports open here too.
3. **Adding an account:** tap **+** on the Codes tab, scan the QR code the website shows, check the name and tap **Add account**. Then type the code AuthCtrl shows into the website to finish turning on 2FA there.
4. **Set up backups:** on the Vault tab, tap **Backup folder** and pick a folder (ideally one that is itself backed up or synced). AuthCtrl writes an encrypted backup there after every change.

Touch and hold an account for copy, edit, favourite, move (or **Reorder by dragging**), reset usage count, QR code and delete. Settings and About are behind the profile picture at the top right of both tabs.

## Security

- **The vault is always encrypted** with AES-256-GCM under a random 256-bit master key, in `~/.local/share/authctrl/vault.json` (readable only by you). The master key is stored only wrapped ("slots", as in Aegis): once by a key made from your password with **scrypt** (N = 2^15, r = 8, p = 1, a random 256-bit salt; the same parameters as Aegis), and, if you turn it on, once by a random key kept in the phone's keyring (gnome-keyring), which AuthCtrl only uses right after fprintd reports a fingerprint match. Adding or removing a fingerprint on the phone turns fingerprint unlock off. Backups and exports only carry the password slot.
- **Locked means locked:** while AuthCtrl is locked, the master key and your accounts are wiped from memory, and nothing of the app is shown behind the lock screen. Closing the app locks it too.
- **Wrong passwords:** after 5 tries you wait 30 seconds, doubling up to 15 minutes. Restarting the app or the phone, or changing the clock, doesn't skip the wait.
- **Forgot your password?** It can't be recovered, by anyone. The lock screen offers to delete the vault and start again. Your backups stay in their folder but need the old password too.
- **Showing secrets** (an account as a QR code, a plain export) asks for your password or fingerprint again.
- No secrets are ever written to logs or to the settings file. Usage counts for the "most used" and "recently used" orders are kept next to the vault (account IDs and numbers only), like Aegis keeps them; they're not in backups.
- The camera is only open while the scanner shows; its frames stay in memory and are never saved. Icon packs are checked before they're unpacked (sizes, number of files, no paths outside the pack's folder), and SVG icons are only drawn when they have no scripts and no links to anything outside the file.

## Install

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add authctrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

On the phone:

```
sudo apk add gtk4.0 libadwaita gnome-keyring libcamera libcamera-ipa
tar xzf AuthCtrl-Linux-1.0.0-aarch64-alpine.tar.gz
cd AuthCtrl-Linux-1.0.0-aarch64-alpine
sh install.sh
```

This installs AuthCtrl for you in `~/.local` (no root). Fingerprint unlock uses the fprintd service (`net.reactivated.Fprint`) when the phone has one: `fprintd`, or on the Fairphone 6 postmarketOS's `fingerprintd`, with a finger set up in the phone's settings. To remove it: `sh install.sh --remove` (your vault stays in `~/.local/share/authctrl`).

## Build from source

See DEVELOPMENT.md. In short: cross-compiled on a PC for aarch64 musl (`scripts/make-release.sh`), `cargo test` runs the ported Android unit tests (RFC 4226, 6238, 7914, 9106 and 7693 vectors, every importer against sample files from the Aegis and Stratum projects).

## Credits

- AuthCtrl reads and writes the [Aegis vault format](https://github.com/beemdevelopment/Aegis/blob/master/docs/vault.md) as documented by Aegis, and uses the same scrypt parameters for the vault password.
- [Aegis](https://github.com/beemdevelopment/Aegis) (GPL-3.0, Copyright (C) Beem Development) was the reference for the file formats of the importers (including the parser for FreeOTP 2 backups, ported from Aegis's), the icon pack format, its matching rule and the icon hash; the source files say so in a header comment.
- The importer test files (`tests/importers`) come from Aegis's and Stratum's test data (both GPL-3.0); see their README. [Stratum](https://github.com/stratumauth/app) was also the reference for Bitwarden folders and Stratum categories.
- QR codes are read by [rqrr](https://github.com/WanzenBug/rqrr) (MIT/Apache-2.0) and drawn by [Project Nayuki's QR code generator](https://github.com/nayuki/QR-Code-generator) (MIT). The camera is reached through libcamera with the same small bridge as CameraCtrl.
- Argon2id and BLAKE2b (for Proton Authenticator's and Stratum's encrypted exports) are written from RFC 9106 and RFC 7693, as in the Android app.

## Licence

GPL-3.0 (see LICENSE). © VKNXWorks

## Not possible on Phosh

- **Hide in screenshots** and **Hide in recent apps** (both Android settings): Phosh has no way for an app to block screenshots or screen recordings, or to blank its preview in the task switcher, so these settings aren't offered. The lock screen and QR codes can't be kept out of screenshots either.
- **Confirming "Forgot password?" with the phone's screen lock:** Linux phones have no prompt an app can ask to check the phone's own PIN, so deleting the vault is confirmed in AuthCtrl's own dialog (Android does the same on phones without a screen lock).
- **Fingerprint unlock tied to the hardware:** Android keeps the fingerprint key in its secure hardware, usable only after a strong biometric match. On Linux the key is kept in the keyring (unlocked with your login) and used after fprintd reports a match; it is turned off when the phone's fingerprints change, as on Android, but it isn't sealed in secure hardware. The password slot is exactly Aegis's either way.
- **Hiding other apps' floating windows over the lock screen:** Phosh has no floating windows of other apps to hide.
- **Leave after copying:** AuthCtrl asks Phosh to minimise its window; going back to "the previous app" as Android does isn't something an app can ask for on Phosh.
- **Widgets, Quick Settings tiles, autofill, cloud sync or anything online:** none, as on Android.
