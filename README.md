# HomeCtrl for Linux phones

A native [Home Assistant](https://www.home-assistant.io) app for Linux phones (postmarketOS, Alpine,
Phosh), in Rust with GTK4 and libadwaita. Part of the Ctrl series by VKNXWorks, with the series'
"Ctrl Tonal" look in HomeCtrl's own cyan. No web view: every screen is native.

## Features

- **Sign in** to one or several Home Assistant servers:
  - a **local and a remote address** per server; the local one is tried first and the remote one is
    used when it can't be reached (also after you leave home: the address is looked for again)
  - **through the browser** on Home Assistant's own login page (also with two-factor codes): HomeCtrl
    waits on 127.0.0.1 for the browser to come back with the sign-in, so no website of its own and no
    internet connection are needed; access tokens are refreshed automatically
  - or with a **long-lived access token**
  - **self-signed certificates** are only trusted after you confirm their SHA-256 fingerprint, and
    only for that server; a changed certificate is refused
  - tokens, refresh tokens and the mobile app registration are **sealed** with a key kept in the
    keyring (gnome-keyring), or with the app lock's PIN
- **Live**: every state as it changes over Home Assistant's WebSocket API (subscribe_entities), with
  areas, devices and the entity registry; reconnects by itself with a growing pause, and a banner
  when it can't
- **Your Home Assistant dashboards** on Home, drawn natively, as the companion app shows them:
  - every dashboard you can see (the default one first, as in the app's sidebar; storage and YAML
    dashboards; Home Assistant's generated default when you haven't made one), picked from the title,
    with the **start dashboard** of your choice in Settings
  - **views** as chips with their titles and icons (and who may see them), **subviews** as screens with
    a back button, and taps that **navigate** between views and dashboards
  - **sections** views (headings, a grid of cards, badges on top), **masonry**, **panel** and
    **sidebar** views (one column on a phone); visibility rules of views, sections, cards and badges
    (state, numeric state, screen, user, time, and/or/not)
  - cards: **tile** (with brightness, cover buttons and position, target temperature, HVAC and preset
    modes, fan speed, toggle and volume features), **entities** (with section, divider, button,
    attribute, weblink, text, buttons and conditional rows, and the header toggle), **button**,
    **glance**, **heading** (with its badges), **entity**, **sensor** (with its graph), **gauge**,
    **history graph**, **statistics graph**, **thermostat**, **humidifier**, **light**, **media
    control**, **weather forecast**, **alarm panel** (with its code), **area** (picture, sensors,
    alerts, toggles), **picture**, **picture entity**, **picture glance**, **markdown** (with
    templates, rendered and followed live by Home Assistant), **logbook**, **to-do list** (check, add),
    **calendar** (the coming week), **grid**, **vertical and horizontal stack**, **conditional**,
    **entity filter**, and **web pages** (iframe, webpage) with a button to open them in the browser
  - Home Assistant's **state colours** and icons, names from the card or the entity, and taps as
    configured: tap, hold and double tap with toggle, more info (HomeCtrl's details), perform action,
    navigate, open a link, Assist, none, and confirmations
  - cards HomeCtrl can't draw (custom cards, maps) become a tidy card with the entities they use, so
    nothing becomes unusable
  - **live**: states as they change, and a dashboard changed in Home Assistant is fetched again; the
    last dashboards are kept per server, so Home shows at once, also offline
  - **All entities**: HomeCtrl's own layout (below), also as the whole of Home with "Use my Home
    Assistant dashboards" off in Settings
- **HomeCtrl's own layout** ("All entities"): a hero with the lights that are on, open covers and locks, the weather and the
  connection; chips for **All**, **Favourites** and every **area**; tiles by area (by device inside an
area, like Home Assistant's generated dashboard) and by kind; hidden, configuration and diagnostic
entities left out as in Home Assistant, unless "Show hidden and diagnostic entities" is on.
  A tap on a tile's icon does the quick thing (toggle, open or close, lock or unlock, run, press,
  play or pause); a tap on the tile opens its details. Cameras, weather and media players get wide
  cards (live picture, temperature and forecast, artwork and playback)
- **Details** for every entity, as a sheet:
  - lights: on/off, brightness, colour temperature, colour (hue slider and swatches), effects
  - switches, input booleans, sirens: on/off
  - covers and valves: open, stop, close, position, tilt
  - climate: target temperature (or low and high), mode, fan mode, preset, swing; water heaters and
    humidifiers likewise
  - media players: artwork, title, previous/play/pause/next, volume and mute, source, sound mode, power
  - fans: on/off, speed, oscillation, preset
  - locks: lock, unlock and open, **asking first** before unlocking or opening
  - alarm panels: arm home/away/night/vacation/custom bypass, disarm and trigger, with the code
  - vacuums and lawn mowers: start, pause, stop, dock, locate, fan speed
  - scenes (activate), scripts (run, stop), automations (on/off, run actions), buttons and input
    buttons (press), counters (+, −, reset), timers (start, pause, cancel, finish), updates (install)
  - helpers: input numbers and numbers (slider or box), input selects and selects, input texts and
    texts, input date/time
  - cameras: a picture every few seconds, and full screen with the **live MJPEG stream** through
    Home Assistant
  - weather: humidity, pressure, wind, visibility and the forecast (daily, twice daily or hourly)
  - **history graph** for every entity (a line for numbers, a timeline for states; 6 h, 24 h, 7 days),
    **all attributes**, and its **logbook**
  - a **star** to add it to your favourites
- **Entities**: every entity, searchable by name, id or area, filtered by kind; things that toggle
  have a switch right in the list
- **Favourites**: add from a searchable list, reorder, remove; they come first on Home
- **Assist**: talk to Home Assistant in sentences (its conversation API), with the agent of your choice
  and suggestions to start with
- **Logbook**: what happened, by day, for the last hour up to 7 days; for one entity from its details
- **Notifications** (Home Assistant's persistent notifications): read and dismiss, with a count on the bell
- **In the background**, opt-in per server (HomeCtrl then keeps running with the window closed and
  starts at login, with `--background` and an XDG autostart entry):
  - Home Assistant's **notifications** as phone notifications, dismissed from the notification too
  - **events** of the types you choose as notifications
  - **this phone as a notify target**: registered as a mobile app device, so
    `notify.mobile_app_<name>` reaches it through the WebSocket push channel (with actions as
    buttons, which fire `mobile_app_notification_action`, `clear_notification` and tags)
  - **battery sensors** (level, state, charging, temperature from UPower) reported through the
    mobile app webhook, every few minutes and when they change
- **App lock** with a PIN (PBKDF2, at least 6 digits, a growing wait after wrong tries) and optional
  **fingerprint** (fprintd), locking as soon as you leave or after a while; with private notifications
- **Theme**: System, Light, Dark or Pure black; colour from the phone's accent; reduce transparency
- **English, Dutch, French and German**, following the phone's language
- **Desktop actions** (long-press in the app grid): Assist, Search entities, Favourites, Notifications;
  and `homectrl://` links (`homectrl://entity/light.kitchen`), which HomeCtrl can be the default for

## Install

On the phone (postmarketOS / Alpine edge, aarch64):

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring
tar -xzf HomeCtrl-Linux-1.0.0-aarch64-alpine.tar.gz
cd HomeCtrl-Linux-1.0.0-aarch64-alpine && sh install.sh
```

UPower (battery sensors) and fprintd (fingerprint unlock) are used when they're there.

## Build

Cross-compiled on a PC (never on the phone):

```sh
scripts/make-sysroot.sh            # once: the phone's libraries in ~/.cache/chatctrl-linux/sysroot-aarch64
scripts/build-phone.sh --release   # target/aarch64-unknown-linux-musl/release/homectrl
scripts/make-release.sh            # the release tarball
PHONE=user@phone scripts/install-phone.sh
```

Translations: `python3 -I scripts/i18n.py table . <Android res dir>` builds `data/i18n/{nl,fr,de}.json`
from the Ctrl series' Android strings and `data/i18n/manual-*.json`.

Testing: `HOMECTRL_TEST=1` runs a separate instance (its own app id `com.vknxworks.HomeCtrl.Test`,
settings folder and keyring items, no autostart entry unless `HOMECTRL_TEST_AUTOSTART=1`). With it:
`HOMECTRL_SEED="<address>|<token>"` adds a server, `HOMECTRL_SEED_BACKGROUND=1` turns on every
background feature for it, `HOMECTRL_THEME=light|dark|black` and `HOMECTRL_WALLPAPER=0` set the look,
`HOMECTRL_TAB=home|entities|assist|logbook` opens a tab, `HOMECTRL_PAGE=you|settings|server|favourites|
notifications|entity/<id>|camera/<id>|logbook/<id>|quick/<id>|assist/<question>|add-server|app-lock|
dashboards|dashboard/<url_path>[/<view>]|dashboard/#entities`
opens a screen (several with commas; the same targets work with `homectrl --open <target>` and
`homectrl://<target>`), `HOMECTRL_SCROLL=<px>` scrolls it, `HOMECTRL_DEBUG=1` logs (never secrets).
Integration tests run against a local Home Assistant Core (`src/it.rs`); `it_dashboards` expects
test dashboards `test-sections`, `test-masonry` and `admin-only` (made with `lovelace/config/save`),
a YAML dashboard `yaml-test`, and runs with `XDG_CONFIG_HOME` in /tmp.

## Licence

GPL-3.0-only, like the other Ctrl apps.

## Not possible on Phosh

There is no Android, so the companion app's Android-only parts don't exist here: no home-screen
widgets, quick-settings tiles or Android Auto; no Wear OS; no NFC tags; no location tracking or zone
enter/leave (postmarketOS phones have no shared location service HomeCtrl could rely on in the
background), and no sensors Android has but Linux doesn't expose (steps, activity, next alarm, Do not
disturb); notification commands meant for Android phones (`command_*`, `request_location_update`) are
ignored. There is no web view: your dashboards are drawn natively, but **custom cards** (JavaScript
add-ons to Home Assistant's web interface, such as Mushroom or button-card) and **web content**
(iframe and webpage cards, which open in the browser instead) aren't rendered, **maps** aren't drawn
(their people and places are listed), dashboard **themes** and card-mod styles aren't applied, a few
newer card types show as a list of their entities and newer tile features are left out (the details
sheet has every control), and Home Assistant's settings pages and add-ons aren't shown. Assist
takes typed sentences only: Phosh has no system speech recogniser. Camera streams use Home
Assistant's MJPEG proxy, not WebRTC or HLS. Notifications can't be hidden from the lock screen by
the app itself (use "Private notifications" with the app lock), and the window can't be hidden from
screenshots or the app switcher.
