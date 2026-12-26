# Changelog

What changed in each release of HomeCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/HomeCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.HomeCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.1.11 (2026-12-26)

Buttons on notifications now only do what HomeCtrl itself has shown there; before, another program on the phone could call one of these actions by its name without a tap. Buttons on notifications from before this update do nothing any more; the next notification works as usual. HomeCtrl now says so when a setting can't be saved, for example because the phone's storage is full. Turning on fingerprint unlock asks for your PIN first, and the page that asks for the PIN in Settings has a back button. Tried on the phone with a made-up Home Assistant: the buttons, before and after a restart, a setting that couldn't be saved, and the update from 1.1.10 with a PIN. The fingerprint part was tried with a stand-in reader, not with a real finger.

## v1.1.10 (2026-12-25)

The keys of the PIN page stay in place while its text changes; at large text, taps could miss. New: short vibrations on switches and PIN keys, and a firmer one for a wrong PIN, in the same places as on Android; what Home Assistant's own pages ask for is passed on too (going by the code). They follow the phone's own feedback setting. Fingerprint not tried.

## v1.1.9 (2026-12-25)

Signing out and removing a server now only count when they are really saved on the phone; if that isn't possible, HomeCtrl says that you are still signed in. An answer from Home Assistant that arrives after you signed out or removed the server no longer brings the sign-in back. After signing out, the start page shows that you are signed out, with a button to sign in again, where it used to keep a turning circle. When a file of HomeCtrl can't be read (servers, settings, the app lock's own file), a copy of it is kept first, HomeCtrl goes on with what could be read and says so once, and the app lock stays on. When you sign out of the last server, the kept copies of a damaged server list go too. When Home Assistant sends a change on to another address, HomeCtrl no longer takes that for done: it says that the change wasn't carried out and to check the server address. Seen on a Fairphone 6 with a made-up server: the update with an app PIN set, damaged files with the message about them, signing out refused while nothing could be saved, and signing out and removing the server while an answer was held back, with a restart after signing out. A notification registration that ends after signing out, and changes sent on to another address, were only tried in automatic tests. A real Home Assistant and fingerprint unlock were not tried.

## v1.1.8 (2026-12-25)

Video on your Home Assistant pages played on while HomeCtrl was locked or behind another app. It now pauses at once and goes on after you unlock or come back. A page's microphone and camera are switched off in the meantime too; that part we could not try with a real microphone or camera yet.

## v1.1.7 (2026-12-24)

HomeCtrl tries all addresses a server name has side by side, so one that doesn't answer no longer holds up the others.
Fixed: when "Sign in again" can't be saved, the server you had stays, and HomeCtrl says what went wrong. It no longer stands still while this phone's keyring is slow, and a full storage is noticed.
Fixed: the app lock now covers everything of HomeCtrl, open dialogs included. After unlocking, what was open and typed is still there.
Fixed: opening a menu no longer counts as leaving the app, so it doesn't lock HomeCtrl.

## v1.1.6 (2026-12-24)

when this phone's keyring is slow or doesn't answer, HomeCtrl says so, waits for it and goes on by itself. It never registers itself again with your Home Assistant because of that.
Fixed: a PIN that couldn't be checked no longer counts as a wrong one, and the app says so.
Fixed: turning the app lock off only happens when your sign-ins can be read without it.
Fixed: the wait after wrong PINs goes on while the app is closed, and doesn't start again.

## v1.1.5 (2026-12-24)

save your settings to a file and restore them, also from HomeCtrl on Android (never your servers, sign-in or PIN). The You page now has Report a bug, Source code, Licence and Support. Long messages at the bottom of the screen are fully readable.

## v1.1.4 (2026-12-23)

With large text, a button whose text takes two lines has room above and below it.

## v1.1.3 (2026-12-23)

Forgot PIN: HomeCtrl now deletes your servers, their sign-in and the stored pages before it turns the app lock off, also when it is stopped halfway, and it asks twice.

## v1.1.2 (2026-12-23)

Fixed: at large text, the German page for adding a server was wider than the screen.

## v1.1.1 (2026-12-22)

when the server or a service in front of it (Cloudflare, a proxy) answers with an error, HomeCtrl's error page now shows the error number and which address was used, with a button to open that address in the browser. Pages are no longer fetched ahead of time, which Cloudflare answers with error 503, and such an answer can never replace the page you are looking at.

## v1.1.0 (2026-12-22)

HomeCtrl is rebuilt. It used to redraw a part of Home Assistant itself, so most custom cards, themes, the settings pages, add-ons, energy graphs and dashboard editing were missing. From this version it shows Home Assistant's own pages, straight from your server, inside the app: everything Home Assistant can do is there. Your servers, sign-in, app lock and settings are kept; you don't have to sign in again. Signing in now happens on Home Assistant's own page inside HomeCtrl instead of in the browser. Only your server's two addresses can fill the window or receive an access token; other websites open in your browser, and what your dashboards embed from elsewhere loads without your sign-in. Each server's pages keep their data in a private folder of their own that is deleted when you sign out. Both addresses of a server are tried at once at start, so away from home you no longer wait for the local one. When the window is out of sight the page closes its connection, so nothing runs in the background unless you turned notifications or sensors on. Downloads go to your Downloads folder; the camera and microphone are only offered when a page of your Home Assistant asks, and HomeCtrl asks you first. Gone: HomeCtrl's own by-area layout and favourites, the natively drawn dashboards and cards, the separate Assist screen and showing the last dashboards offline; Home Assistant's own pages take their place. Also fixed: a notification connection that was closed no longer reopens itself. HomeCtrl now needs the webkit2gtk-6.0 package (the apk package pulls it in).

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
