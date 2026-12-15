# AuthCtrl for Linux phones: development

Notes for building and testing AuthCtrl. For what the app does and how to install it, see README.md.

## Layout

- `src/core/` (the `authcore` library, no GTK): codes (`otp.rs`), Base32/hex/Base64 (`codec.rs`), JSON that keeps field order and number text (`json.rs`), otpauth links (`uri.rs`), the Aegis vault format (`aegis.rs`), every importer (`importers.rs`), Google Authenticator transfers (`migration.rs`), list order and moves (`arrange.rs`), icon packs and the SVG check (`iconpacks.rs`, `zip.rs`), Argon2id/BLAKE2b (`argon2.rs`), the RustCrypto wrappers (`crypto.rs`), QR reading (`qr.rs`). Ported from the Android app's `core` package, with its unit tests (`format_tests.rs` and the `tests` modules).
- `src/data/`: settings, the vault store (slots, lockout, fingerprint slot), usage counts, icon packs on disk, backups, the keyring key (`keys.rs`, as in PrintCtrl), fprintd.
- `src/ui/`: the screens. `blurbar.rs`, `release.rs`, `soak.rs` and `frametest.rs` are the series' shared files (byte-identical in every Ctrl app).
- `src/camera.rs` + `cpp/`: CameraCtrl's libcamera bridge (`ccam.cpp`), for the QR scanner.

## Build

Cross-compiled on a PC, never on the phone:

```
scripts/make-sysroot.sh            # once: Alpine aarch64 sysroot with GTK and libadwaita, and libcamera's headers
scripts/make-release.sh            # target/release-pkg/AuthCtrl-Linux-<version>-aarch64-alpine.tar.gz
PHONE=user@172.16.42.1 scripts/install-phone.sh
```

`cargo build` and `cargo test` on the PC for quick checks (without libcamera a stub bridge with no cameras is built). Translations: `python3 -I scripts/i18n.py table . <Android repo>/app/src/main/res` builds `data/i18n/{nl,fr,de}.json` from the Android app's strings plus `data/i18n/manual-*.json` and lists what's missing in `data/i18n/missing.tsv` (keep it empty). The app icon: `python3 -I scripts/make-icon.py data/icons/launcher-object.webp data/icons/com.vknxworks.AuthCtrl.png` (the Android launcher's night foreground on the Ctrl tile).

## Test hooks

Only in builds with the `testhooks` feature (`scripts/build-phone.sh --profile phonetest --features testhooks`); release builds never have them (check with `strings`). See the module comment of `src/ui/testing.rs`:

- `AUTHCTRL_TEST=1`: a separate instance (app id `com.vknxworks.AuthCtrl.Test`, folders `authctrl-test`, its own keyring items); `AUTHCTRL_TEST_KEYS_DIR=<dir>` keeps the fingerprint key in a file there instead of the keyring (headless checks).
- `AUTHCTRL_TEST_SEED=<n>`: a new vault with n made-up accounts (every type, favourites, groups); `AUTHCTRL_TEST_UNLOCK=<password>` unlocks at start (default password `test-password`).
- `AUTHCTRL_TAB=codes|vault`, `AUTHCTRL_PAGE=<step>;<step>…` (1.2 s apart): `you`, `settings`, `settings-end`, `groups`, `iconpacks`, `add`, `new`, `edit:<n>`, `menu:<n>`, `tap:<n>`, `reorder`, `qr:<n>`, `qr-all`, `google`, `import:<file>`, `picture:<file>`, `iconpack:<zip>`, `link:<otpauth link>`, `dialogpw:<text>`, `button:<label>`, `prefs:<key>=<value>,…`, `reauth`, `password`, `egg-matrix`, `egg-gold`, `lock`, `scan`, `back`, `home`, `wait`.
- `AUTHCTRL_SHOTS=<ms>:<file.png>,…` renders the window to PNG files (cairo, no blur) and reports what sticks out of the window; `AUTHCTRL_QUIT_AFTER=<ms>`.
- `AUTHCTRL_TEST_FRAMES=<s>[,<s>]` scrolls the code list under the floating bar and prints frame times; `CTRL_BLUR=0`, `CTRL_BLUR_RADIUS=<dp>`.
- `AUTHCTRL_TEST_SOAK=<s>` steps through the screens (lock and unlock included) for long runs; `CTRL_TEST_RELEASE=1` reports whether each closed screen was freed. `AUTHCTRL_TEST_FONT=1.25` (or `CTRL_FONT_SCALE=1.25`) checks large text.

Testing never uses real accounts: the vaults are made-up, the importer samples are the Aegis/Stratum test files, QR pictures are generated (`qrencode`, `authcore::qr::render`). The camera scanner is never pointed at anything in tests.

## Releases

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.
