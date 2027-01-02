# Changelog

What changed in each release of HomeCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/HomeCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.HomeCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.1.21 (2027-01-02)

**Improved:** With the phone on its side and the keyboard open, the field you type in stays in sight in a few more cases.

**Under the hood:** the libraries for the connection to the keyring are up to date. When a server sends HomeCtrl on to another address, that address is no longer told where it came from. A file that is being saved for the first time at the very moment it is read is no longer taken for a damaged one.

## v1.1.20 (2026-12-31)

**Fixed: a rare crash.** HomeCtrl could, rarely, close by itself while a window to save a file closed.

Nothing else in it is different to use.

Seen on a PC with the phone's system and a made-up server: a settings file saved, cancelled and replaced; the server's name and remote address, the device name and the event types changed, saved and read back; every page of the app itself in German and French on a screen of 360 points; at rest at most 110 ms of processor time in 30 seconds. On a Fairphone 6: the update from 1.1.19 with a PIN, a wrong and the right PIN, and three fresh starts. Not tried: a real Home Assistant, and the window to save a file on the phone itself. The crash was too rare to show that it is gone in the app itself.

## v1.1.19 (2026-12-30)

**Fixed: "Forgot PIN?" asks the keyring first.** When the phone's keyring stayed shut, what HomeCtrl keeps on the phone could already be erased although the app lock stayed on. Now nothing is erased until the keyring is open.

Checked on a PC with the phone's system and made-up data: "Forgot PIN?" with the phone's question refused, the keyring's question closed, not answered, and answered after 25 seconds, and with the PIN typed in the meantime; the pages on a screen of 360 points, in German and French, also with large text. On a Fairphone 6: updated from the last version with an app PIN, a wrong and the right PIN, five starts. Not tried: a real finger on the screen.

## v1.1.18 (2026-12-30)

**Fixed:** when you closed the question for the keyring's password, "Try again" on the page "Your sign-in can't be read now" did nothing. It now asks for the password once more.

Checked on a PC with the phone's system and a made-up server: the keyring's password refused, "Try again", the password, and the page is there; 400 starts one after another, half of them with the app lock on and half on one processor core. On a Fairphone 6: updated from the last version with an app PIN, a wrong and the right PIN, five starts. Not tried: a real finger on the screen.

## v1.1.17 (2026-12-30)

**Fixed:** turning the app lock off could lose a sign-in that was renewed at that very moment: you then had to sign in to that server again. It is now kept.

**Fixed:** a PIN typed while the phone asks for the keyring's password now says "Waiting for the keyring", and HomeCtrl opens by itself after the answer.

**Fixed:** after unlocking, the window could stand still while the keyring was silent. It no longer waits for it.

Checked on a PC with the phone's system and made-up data: the keyring's password asked and answered late, also with a PIN typed in the meantime; the app lock turned off while the sign-in was written again and again; the pages in German with large text and long names; 400 starts one after another, half of them with the app lock on and half on one processor core. On a Fairphone 6: updated from the last version with an app PIN, a wrong and the right PIN, five starts. Not tried: a real finger on the screen.

## v1.1.16 (2026-12-30)

With the phone on its side, the page for your PIN goes back to its top after a wrong PIN, so you see "Wrong PIN" or how long to wait. Before, that text stayed out of sight when you had scrolled down to the lower digits. Checked on a Fairphone 6, with no server added, and a test build of the same code: updated from 1.1.15 with a PIN, a wrong PIN refused, PIN changed, after a restart the old one is refused and the new one opens. On a PC with the phone's system: the lock page on its side at two text sizes with wrong PINs, the wait and the right PIN, and 100 starts with and without a PIN. Not tried: turning the phone itself, a real finger.

## v1.1.15 (2026-12-30)

**A new icon**, drawn like those of the other Ctrl apps. In the settings a choice such as "Follow system" stays on one line; with very large text it goes under the title, and headings go on in a second line instead of being cut off. Long German words are divided with a hyphen.

**The app lock.** With a keyboard, Enter gives your PIN also when a digit button has the focus; before, it typed that digit. After "Forgot PIN?" and Cancel you can type at once. And "Forgot PIN?" erases nothing any more if you opened the app with your finger while your phone was still asking for its password.

Tested on a PC with the phone's system, without a Home Assistant server: the You page, the settings, a server's own page and "Add server" in German and French in very large text, and in English in normal and very large text; the PIN page with a keyboard, the PIN page and its questions in German and French in very large text upright and on its side; "Forgot PIN?" refused, agreed to, and agreed to after the app was opened by a made-up fingerprint. On a Fairphone 6, with a made-up Home Assistant: the update from an earlier build with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the phone's own password prompt and fingerprint reader.

## v1.1.14 (2026-12-29)

**Better:** when you turn the phone while typing, or the keyboard opens, the field you type in stays in sight and you go on typing in it.

**Fixed:** in the largest text size, the You page became wider than the screen after you turned the phone upright, so its right edge was cut off. And "Support HomeCtrl" shows all its words, also in German.

**Fixed:** "Forgot PIN?" only says it is done when HomeCtrl's key is gone from the keyring too. If the keyring doesn't answer, the app lock stays on and you can try again.

**Fixed:** the app PIN and the saved sign-ins survive a change of the phone's keyring service (from gnome-keyring to oo7). Before, a PIN changed after such a switch could end up in the keyring twice. Found by testing on a PC. Also closed: in rare cases a check at the start could keep the app from opening (seen in another Ctrl app, not in this one).

Checked on a Fairphone 6 with a made-up server: update from 1.1.13 with a PIN, a wrong PIN refused, still signed in. The rest was checked on a PC with the phone's system. Not tried: turning the phone itself, and scrolling with a real finger.

## v1.1.13 (2026-12-28)

Long messages at the bottom of the screen are whole with large text. Their first and last lines hung outside the dark bubble and couldn't be read.
- **Fixed:** Switching to another server far down the You page no longer makes the page jump up.

## v1.1.12 (2026-12-27)

The page of a proxy or of a Wi-Fi that wants a sign-in is no longer taken for a sign-out by Home Assistant: the live connection goes on trying, with longer and longer pauses; before, it stopped until you opened the app anew (found by reading the code). When a saved sign-in is damaged, the app says so, and the sign-ins of your other servers are still sealed with the PIN. When the app lock comes on while your PIN is being checked or while "Turn off app lock" is still at work, the lock now stays on and the PIN is asked again; before, the lock could go off anyway (found by reading the code). Unlocking with your fingerprint: the app asks for your finger on every lock while it is in front, stops asking when you leave it, and tries once more when another program has the reader. Before, the reader could stay busy after you left, so that nothing else could use it. When the app locks while you are changing your PIN and a finger opens it again, the current PIN is asked first once more; before, a new PIN could be set without it. When you turn on "Unlock with fingerprint" and leave Settings before you touch the reader, the question for your finger ends; before, it went on, and a later touch still turned it on. A setting you change now counts everywhere in the app at once. The delete key of the PIN page has a name for screen readers. Short messages at the bottom are no longer broken inside a word, and long ones stay inside their frame. With very large text, pages are no longer wider than the screen: long words go on a second line.

Checked on a PC with the phone's system: the pages at three text sizes in four languages, the lock while the PIN is being checked or changed, a damaged sign-in, a proxy's page in front of the server, and the fingerprint with a stand-in reader; all against a made-up server. Checked on a Fairphone 6, against a made-up server on the phone itself: the update keeps your PIN and your sign-in, a wrong PIN is refused, after changing it only the new one opens the app, and the lock page in German with very large text. Not tried: a real finger, a screen reader.

## v1.1.11 (2026-12-26)

**Fixed:** Buttons on notifications now only do what HomeCtrl itself has shown there; before, another program on the phone could call one of these actions by its name without a tap. Buttons on notifications from before this update do nothing any more; the next notification works as usual. HomeCtrl now says so when a setting can't be saved, for example because the phone's storage is full. Turning on fingerprint unlock asks for your PIN first, and the page that asks for the PIN in Settings has a back button. Tried on the phone with a made-up Home Assistant: the buttons, before and after a restart, a setting that couldn't be saved, and the update from 1.1.10 with a PIN. The fingerprint part was tried with a stand-in reader, not with a real finger.

## v1.1.10 (2026-12-25)

The keys of the PIN page stay in place while its text changes; at large text, taps could miss. New: short vibrations on switches and PIN keys, and a firmer one for a wrong PIN, in the same places as on Android; what Home Assistant's own pages ask for is passed on too (going by the code). They follow the phone's own feedback setting. Fingerprint not tried.

## v1.1.9 (2026-12-25)

**Fixed:** Signing out and removing a server now only count when they are really saved on the phone; if that isn't possible, HomeCtrl says that you are still signed in. An answer from Home Assistant that arrives after you signed out or removed the server no longer brings the sign-in back. After signing out, the start page shows that you are signed out, with a button to sign in again, where it used to keep a turning circle. When a file of HomeCtrl can't be read (servers, settings, the app lock's own file), a copy of it is kept first, HomeCtrl goes on with what could be read and says so once, and the app lock stays on. When you sign out of the last server, the kept copies of a damaged server list go too. When Home Assistant sends a change on to another address, HomeCtrl no longer takes that for done: it says that the change wasn't carried out and to check the server address. Seen on a Fairphone 6 with a made-up server: the update with an app PIN set, damaged files with the message about them, signing out refused while nothing could be saved, and signing out and removing the server while an answer was held back, with a restart after signing out. A notification registration that ends after signing out, and changes sent on to another address, were only tried in automatic tests. A real Home Assistant and fingerprint unlock were not tried.

## v1.1.8 (2026-12-25)

Video on your Home Assistant pages played on while HomeCtrl was locked or behind another app. It now pauses at once and goes on after you unlock or come back. A page's microphone and camera are switched off in the meantime too; that part we could not try with a real microphone or camera yet.

## v1.1.7 (2026-12-24)

**Fixed:** HomeCtrl tries all addresses a server name has side by side, so one that doesn't answer no longer holds up the others.
Fixed: when "Sign in again" can't be saved, the server you had stays, and HomeCtrl says what went wrong. It no longer stands still while this phone's keyring is slow, and a full storage is noticed.
Fixed: the app lock now covers everything of HomeCtrl, open dialogs included. After unlocking, what was open and typed is still there.
Fixed: opening a menu no longer counts as leaving the app, so it doesn't lock HomeCtrl.

## v1.1.6 (2026-12-24)

when this phone's keyring is slow or doesn't answer, HomeCtrl says so, waits for it and goes on by itself. It never registers itself again with your Home Assistant because of that.
Fixed: a PIN that couldn't be checked no longer counts as a wrong one, and the app says so.
Fixed: turning the app lock off only happens when your sign-ins can be read without it.
Fixed: the wait after wrong PINs goes on while the app is closed, and doesn't start again.

## v1.1.5 (2026-12-24)

**New:** save your settings to a file and restore them, also from HomeCtrl on Android (never your servers, sign-in or PIN). The You page now has Report a bug, Source code, Licence and Support. Long messages at the bottom of the screen are fully readable.

## v1.1.4 (2026-12-23)

With large text, a button whose text takes two lines has room above and below it.

## v1.1.3 (2026-12-23)

Forgot PIN: HomeCtrl now deletes your servers, their sign-in and the stored pages before it turns the app lock off, also when it is stopped halfway, and it asks twice.

## v1.1.2 (2026-12-23)

Fixed: at large text, the German page for adding a server was wider than the screen.

## v1.1.1 (2026-12-22)

**Changed:** when the server or a service in front of it (Cloudflare, a proxy) answers with an error, HomeCtrl's error page now shows the error number and which address was used, with a button to open that address in the browser. Pages are no longer fetched ahead of time, which Cloudflare answers with error 503, and such an answer can never replace the page you are looking at.

## v1.1.0 (2026-12-22)

**Changed:** HomeCtrl is rebuilt. It used to redraw a part of Home Assistant itself, so most custom cards, themes, the settings pages, add-ons, energy graphs and dashboard editing were missing. From this version it shows Home Assistant's own pages, straight from your server, inside the app: everything Home Assistant can do is there. Your servers, sign-in, app lock and settings are kept; you don't have to sign in again. Signing in now happens on Home Assistant's own page inside HomeCtrl instead of in the browser. Only your server's two addresses can fill the window or receive an access token; other websites open in your browser, and what your dashboards embed from elsewhere loads without your sign-in. Each server's pages keep their data in a private folder of their own that is deleted when you sign out. Both addresses of a server are tried at once at start, so away from home you no longer wait for the local one. When the window is out of sight the page closes its connection, so nothing runs in the background unless you turned notifications or sensors on. Downloads go to your Downloads folder; the camera and microphone are only offered when a page of your Home Assistant asks, and HomeCtrl asks you first. Gone: HomeCtrl's own by-area layout and favourites, the natively drawn dashboards and cards, the separate Assist screen and showing the last dashboards offline; Home Assistant's own pages take their place. Also fixed: a notification connection that was closed no longer reopens itself. HomeCtrl now needs the webkit2gtk-6.0 package (the apk package pulls it in).

## v1.0.6 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.5 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.4 (2026-12-14)

Button cards are as tall as their content, exactly like Home Assistant's (icon 40% of the card width), and cards are never stretched to fill the page.

## v1.0.3 (2026-12-14)

The home screen no longer runs wider than the phone, button cards are no longer giant, sections follow Home Assistant's grid exactly, and dashboards no longer use a monospace font. Native custom cards: all nine Bambu Lab cards (print status, control, AMS, spool, errors, skip objects, filament), the ccwgtv remote card, the Universal/Android TV remote card, and the Xiaomi vacuum map card with Dreame support (rooms, zones, points).

## v1.0.2 (2026-12-14)

HomeCtrl now follows the official Home Assistant app's layout in the Ctrl look: side drawer with your sidebar (same order and hidden pages), top bar with view tabs like Home Assistant, sections and masonry views on the same 12-column grid with the same tile and card sizes, Home Assistant's new default Overview with area pages, more-info style details sheets (tall sliders, climate dial), History, Energy, Media, To-do and Calendar pages, and Home Assistant's own icons.

## v1.0.1 (2026-12-14)

Home now shows your own Home Assistant dashboards, drawn natively: views, sections, badges and almost all standard cards with their tap actions, live updates and an offline cache. Custom cards show their entities as rows. All entities hides hidden, disabled and diagnostic entities like the official app (switch in Settings). New settings: use my dashboards, start dashboard.

## v1.0.0 (2026-12-14)

First release.
