# AuthCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/AuthCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/AuthCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/AuthCtrl-Linux?label=release)](https://github.com/VoidedKN0X/AuthCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

**An offline two-factor authenticator: your sign-in codes in an encrypted vault that never leaves your phone.**

AuthCtrl makes the six-digit codes websites ask for when you sign in with two-factor authentication (2FA). Scan the QR code a site shows, and AuthCtrl keeps the account in a vault encrypted with your password, with optional fingerprint unlock. It never goes online, backs up to a folder you choose, and reads and writes the same vault format as [Aegis](https://github.com/beemdevelopment/Aegis), so you can move between AuthCtrl (Linux or Android), Aegis and back whenever you like.

A native Rust + GTK4/libadwaita app for postmarketOS / Alpine with Phosh, built and tested on the Fairphone 6: the Linux version of the Android app [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl), with the same features, wording and Ctrl Tonal look (AuthCtrl's colour is amber). Part of the VKNXWorks Ctrl series.

AuthCtrl is an independent app; it is not affiliated with or endorsed by Aegis Authenticator or Beem Development.

## Screenshots

<p>
  <img src="data/screenshots/1-codes.png" width="200" alt="Your codes, with favourites and groups">
  <img src="data/screenshots/2-edit-account.png" width="200" alt="Adding or editing an account">
  <img src="data/screenshots/3-vault.png" width="200" alt="The encrypted vault, backups and exports">
</p>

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
- **Short vibrations** when you switch tabs or flip a switch; a firmer one when you copy a code, hold an account or start dragging one to another place. They follow the phone's own feedback setting (feedbackd): on silent nothing vibrates. The setting **Vibrate** turns off the firmer ones.
- **English, Dutch, French and German**, following the phone's language.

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
tar xzf AuthCtrl-Linux-<version>-aarch64-alpine.tar.gz
cd AuthCtrl-Linux-<version>-aarch64-alpine
sh install.sh
```

This installs AuthCtrl for you in `~/.local` (no root). Fingerprint unlock uses the fprintd service (`net.reactivated.Fprint`) when the phone has one: `fprintd`, or on the Fairphone 6 postmarketOS's `fingerprintd`, with a finger set up in the phone's settings. To remove it: `sh install.sh --remove` (your vault stays in `~/.local/share/authctrl`).

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum AuthCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify AuthCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/AuthCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Getting started

1. **Choose a password** of at least 8 characters, and turn on fingerprint unlock if your phone has a fingerprint set up. **Write the password down somewhere safe: it can't be recovered.**
2. **Moving from another app?** On the **Vault** tab, tap **Import from a file** and pick the export of Aegis, 2FAS, andOTP, FreeOTP, FreeOTP+, Bitwarden, Proton Authenticator, Stratum or Ente Auth, or **Scan a Google Authenticator export**. AuthCtrl for Android's backups and exports open here too.
3. **Adding an account:** tap **+** on the Codes tab, scan the QR code the website shows, check the name and tap **Add account**. Then type the code AuthCtrl shows into the website to finish turning on 2FA there.
4. **Set up backups:** on the Vault tab, tap **Backup folder** and pick a folder (ideally one that is itself backed up or synced). AuthCtrl writes an encrypted backup there after every change.

Touch and hold an account for copy, edit, favourite, move (or **Reorder by dragging**), reset usage count, QR code and delete. Settings and About are behind the profile picture at the top right of both tabs.

## Privacy

AuthCtrl never goes online: it has no network code, no server of its own and no analytics. The links on the You page open in your browser, only when you tap them.

## Security

- **The vault is always encrypted** with AES-256-GCM under a random 256-bit master key, in `~/.local/share/authctrl/vault.json` (readable only by you). The master key is stored only wrapped ("slots", as in Aegis): once by a key made from your password with **scrypt** (N = 2^15, r = 8, p = 1, a random 256-bit salt; the same parameters as Aegis), and, if you turn it on, once by a random key kept in the phone's keyring (gnome-keyring), which AuthCtrl only uses right after fprintd reports a fingerprint match. Adding or removing a fingerprint on the phone turns fingerprint unlock off. Backups and exports only carry the password slot.
- **Locked means locked:** while AuthCtrl is locked, the master key and your accounts are wiped from memory, and nothing of the app is shown behind the lock screen. Closing the app locks it too.
- **Wrong passwords:** after 5 tries you wait 30 seconds, doubling up to 15 minutes. Restarting the app or the phone, or changing the clock, doesn't skip the wait.
- **Forgot your password?** It can't be recovered, by anyone. The lock screen offers to delete the vault and start again, after you confirm with the phone's own password. Your backups stay in their folder but need the old password too.
- **Showing secrets** (an account as a QR code, a plain export) asks for your password or fingerprint again.
- No secrets are ever written to logs or to the settings file. Usage counts for the "most used" and "recently used" orders are kept next to the vault (account IDs and numbers only), like Aegis keeps them; they're not in backups.
- The camera is only open while the scanner shows; its frames stay in memory and are never saved. Icon packs are checked before they're unpacked (sizes, number of files, no paths outside the pack's folder), and SVG icons are only drawn when they are plain drawings: no scripts, no links to anything outside the file, and nothing that could keep the phone drawing without end. JPEG XL pictures are not opened.

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/AuthCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## Not possible on Phosh

- **Hide in screenshots** and **Hide in recent apps** (both Android settings): Phosh has no way for an app to block screenshots or screen recordings, or to blank its preview in the task switcher, so these settings aren't offered. The lock screen and QR codes can't be kept out of screenshots either.
- **Confirming "Forgot password?" with the phone's screen lock:** Linux phones have no prompt an app can ask to check the phone's own PIN. Deleting the vault is confirmed in AuthCtrl's own dialog and then with the phone's password in the system's own prompt (polkit), so someone who merely holds your unlocked phone can't wipe your codes.
- **Fingerprint unlock tied to the hardware:** Android keeps the fingerprint key in its secure hardware, usable only after a strong biometric match. On Linux the key is kept in the keyring (unlocked with your login) and used after fprintd reports a match; it is turned off when the phone's fingerprints change, as on Android, but it isn't sealed in secure hardware. The password slot is exactly Aegis's either way.
- **Hiding other apps' floating windows over the lock screen:** Phosh has no floating windows of other apps to hide.
- **Leave after copying:** AuthCtrl asks Phosh to minimise its window; going back to "the previous app" as Android does isn't something an app can ask for on Phosh.
- **Widgets, Quick Settings tiles, autofill, cloud sync or anything online:** none, as on Android.

## Build from source

See DEVELOPMENT.md. In short: cross-compiled on a PC for aarch64 musl (`scripts/make-release.sh`), `cargo test` runs the ported Android unit tests (RFC 4226, 6238, 7914, 9106 and 7693 vectors, every importer against sample files from the Aegis and Stratum projects).

## Credits

- AuthCtrl reads and writes the [Aegis vault format](https://github.com/beemdevelopment/Aegis/blob/master/docs/vault.md) as documented by Aegis, and uses the same scrypt parameters for the vault password.
- [Aegis](https://github.com/beemdevelopment/Aegis) (GPL-3.0, Copyright (C) Beem Development) was the reference for the file formats of the importers (including the parser for FreeOTP 2 backups, ported from Aegis's), the icon pack format, its matching rule and the icon hash; the source files say so in a header comment.
- The importer test files (`tests/importers`) come from Aegis's and Stratum's test data (both GPL-3.0); see their README. [Stratum](https://github.com/stratumauth/app) was also the reference for Bitwarden folders and Stratum categories.
- QR codes are read by [rqrr](https://github.com/WanzenBug/rqrr) (MIT/Apache-2.0) and drawn by [Project Nayuki's QR code generator](https://github.com/nayuki/QR-Code-generator) (MIT). The camera is reached through libcamera with the same small bridge as CameraCtrl.
- Argon2id and BLAKE2b (for Proton Authenticator's and Stratum's encrypted exports) are written from RFC 9106 and RFC 7693, as in the Android app.

## Support the project

AuthCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/AuthCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| **AuthCtrl** (this app) | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0 (see LICENSE). © VKNXWorks
