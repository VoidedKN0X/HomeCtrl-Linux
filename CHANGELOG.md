# Changelog

What changed in each release of HomeCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/HomeCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.HomeCtrl.metainfo.xml`), which is what GNOME Software shows.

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
