# Changelog

What changed in each release of AuthCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/AuthCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.AuthCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.30 (2027-01-02)

**Improved:** With the phone on its side and the keyboard open, a long title takes one line instead of two, and the field you type in stays in sight in a few more cases.

**Under the hood:** the libraries for the connection to the keyring are up to date.

## v1.0.29 (2026-12-31)

**Fixed: choosing a file no longer locks the vault.** With "Lock again: as soon as you leave", AuthCtrl could lock itself while its own file window was open, so a backup, a restore or an import was never done. This happened where the phone has no file window of its own for apps.

**Fixed: when the vault locks while you are choosing,** the file you chose was dropped without a word. After unlocking, AuthCtrl now says that nothing was done and asks you to choose again. A settings file you were saving is still saved.

**Fixed: Settings after a restore.** The page went on showing the old choices until it was opened again; now it shows the restored ones at once.

**Security.** The time until the vault locks also counts while a file window is open.

**Fixed: a rare crash.** AuthCtrl could, rarely, close by itself while a window to save a file closed.

Checked on a PC with the phone's system and made-up accounts: 100 files saved or cancelled in a row with each kind of file window; an export, an import, a picture and a backup folder chosen with the vault locking in between; the time until it locks; every page in German and French on a screen of 360 points; the pages at rest. On a Fairphone 6: updated from the last version, a wrong and the right password, five starts. Not tried: a file window on the phone itself.

## v1.0.28 (2026-12-30)

With large text, the grey hint in an empty field stays whole: its letters get smaller or its text is shorter; before, its end was cut off. The last line of the sheet for adding an account no longer stands on the edge of the screen. Escape works again right after a backup's codes come up behind its password question. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.27 with an account in it, the password changed, after a restart the old one is refused and the new one opens, and the search tried. On a PC with the phone's system: every page in German and French at twice the text size, and 100 starts. Not tried: turning the phone itself, a real finger.

## v1.0.27 (2026-12-30)

A drawing (SVG) made so that it never finishes, as the picture of an account, could keep AuthCtrl busy. Such drawings are left out; ordinary ones show as before. With large text, the name of a service and an account and longer headings go on in a second line instead of ending in "…". Checked on a PC with the phone's system: a folder of such drawings and damaged pictures beside good ones, long names at twice the text size, and 100 starts open and locked. On a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.26 with a password and one account, password changed, after a restart the old one is refused and the new one opens, the account is still there. Not tried: a real finger.

## v1.0.26 (2026-12-30)

**Damaged pictures no longer keep the phone busy.** A damaged JPEG XL picture, or an SVG drawing made for it, could make the system's picture reader run without end. AuthCtrl opens no JPEG XL pictures any more and draws only plain SVG icons, away from the page you're on; an account whose picture isn't shown has its letter, and nothing is removed from your accounts or icon packs. Of 1,500 app icons tried, 1,479 are shown.

**Pictures of accounts have one size.** Some drawings and wide pictures stood larger in the list than others and pushed the name aside.

**Titles are whole at large text,** over up to three lines. In German "Move to another phone" is now "Auf anderes Smartphone übertragen".

**The lock page on its side.** After a wrong password the page shows the message with the password field below it, also when it was scrolled down.

Your vault, its password and the codes are untouched.

Tested on a PC with the phone's system: damaged JPEG XL files, a drawing made to never end and a picture of 60,000 by 60,000 pixels as account pictures and in an icon pack, beside good ones; 21 pages in German and French in very large text; the lock page upright and on its side; 400 starts, half of them locked. On a Fairphone 6 with made-up accounts: a vault of 1.0.25 opened after the update with the same accounts and pictures, the codes compared with separately calculated ones, a wrong password, "Forgot password?" refused, an icon pack of 300 icons, five starts while locked. Not tried: the phone's own password prompt and fingerprint reader.

## v1.0.25 (2026-12-29)

"Forgot password?" could delete the vault although it had just been opened: that happened when you opened AuthCtrl with your fingerprint while the phone's own password question was still there, and then answered it. Now the vault only goes when AuthCtrl stayed locked the whole time. The lock page says what it waits for, and that nothing was deleted when you say no. With a real keyboard, Escape leaves the page with the export codes. Tested on a phone with a stand-in for the fingerprint reader and for the phone's password question, not with a real finger.

## v1.0.24 (2026-12-29)

A swipe from the left edge now leaves the page with the export codes; it went back one code instead. "Nothing matches" fits on the screen when the phone is on its side. The symbol in the first card on the You page keeps its square. The key in the app icon is larger and in the middle.

## v1.0.23 (2026-12-29)

Short messages such as "Code copied" stay on one line; at normal text size this one stood on two. Seen on a Fairphone 6 and gone there, at normal and double text size; the update from 1.0.22 with a password, a change of the password and a restart were checked there too.

## v1.0.22 (2026-12-29)

Long notes: when you typed past the bottom of the screen in the note of an account, the page stayed where it was and you no longer saw what you wrote. Now the page follows the line you type. Ordering accounts: the handle follows your drag over the whole list, also over several rows and while the list scrolls along at the top or bottom. In a low window (the phone on its side, with the keyboard open) the big title and the groups step aside, so what you type and the first codes stay readable. Tested on a PC with the phone's system, at normal and double text size; typing a long note and the update from 1.0.21 with a password, a change of the password and a restart were also checked on a Fairphone 6. Not tried: ordering with a real finger, and typing with the phone's own keyboard while it lies on its side.

## v1.0.21 (2026-12-28)

Large text: a code's line no longer makes the page wider than the screen, the page with the QR codes for another phone scrolls instead of leaving the code below the screen, and long answers of a question take a second line. If you close the keyring's password prompt, it now comes up again the next time you use or turn on the fingerprint; before, that only worked after a new start. The key for the fingerprint is read back from the keyring before it is used. A rare case in which the app wouldn't have opened is gone; it was found by reading the code and never seen in AuthCtrl. Tested on a PC with the phone's system and a stand-in fingerprint reader: the closed prompt, the fingerprint off and on, large text. On a Fairphone 6: the update from 1.0.20 with an account in it, with a change of the password and a restart. A real finger was not tried.

## v1.0.20 (2026-12-27)

A message such as "This picture can't be used." now shows on the sheet that is open instead of behind it.

## v1.0.19 (2026-12-27)

In a list longer than the screen, the codes further down could stand still and be out of date: after scrolling, a row kept the code (and the ring) it had when it came into view. Every row in view now moves on each second. Tapping an account always copied the right code, also before. If a site refused a code that you typed over, try again with this version. (Tried with 60 made-up accounts on a Fairphone 6 and on a PC with the phone's system, against codes worked out separately. The copied code was checked on the PC only.)

- A photo taken with the phone turned no longer lies on its side when you use it as an account's picture. Pictures set before stay as they are: choose the photo again.

## v1.0.18 (2026-12-27)

Leaving Settings while AuthCtrl asked for your finger could still turn fingerprint unlock on. The question now ends when you leave the page. (Seen on a Fairphone 6 with a stand-in fingerprint reader; not tried with a real finger.)

- Turning fingerprint unlock on or off no longer moves the Settings page.

## v1.0.17 (2026-12-27)

**Fixed:** - After unlocking with a fingerprint the app now also locks when you leave it within a few seconds; before, it could stay open in the background for a while. Found in our own tests.
- When the app locks while the file window of an export is open, nothing is written any more and the file you chose stays as it was.

**Better:**

- Pages no longer run off the screen with very large text in German and French, buttons show their whole text, and longer names and descriptions of settings aren't cut off after two lines.
- The corners of a long message no longer cut into its words.

Security: stricter checks when you change the password, show a secret or a QR code, export without encryption or turn on the fingerprint.

Tried on a Fairphone 6 with made-up accounts and a stand-in fingerprint reader, with the update from 1.0.16: the vault file, the codes and the settings stay the same, and a changed password works. On a PC with the phone's system: backups and exports of 1.0.16 and Aegis files restored, the app ended in the middle of a password change, a full disk, French. Not tried with a real finger or a real camera.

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

**Fixed:** importing a list of links showed the start of every line that couldn't be read, and that could include the account's secret. The list now gives only the line's number and the reason, in your phone's language.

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
