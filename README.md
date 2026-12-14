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
- **Home Assistant's layout**, as its companion app shows it, in the Ctrl look:
  - a **navigation drawer** (the ☰ at the top left, or a swipe from the left edge) with Home
    Assistant's sidebar for you: your dashboards with their icons, in the **order and with the hidden
    pages** you set in Home Assistant (its sidebar settings), then Energy, Map, Activity, History,
    Media, To-do lists and Calendar, and at the bottom **Settings** (HomeCtrl's own and the server;
    with Home Assistant's count of updates and repairs), **Notifications** (with their count) and
    **you**; pages HomeCtrl doesn't draw (add-ons, custom panels) open in the browser
  - Home Assistant's **top bar** on every page: the ☰ (with a dot when something waits), the
    dashboard's **view tabs** (the view's icon when it has one, else its title; the dashboard's
    title when there is one view), and the **⋮ menu** with Search Home Assistant, Assist, Refresh
    (YAML dashboards) and All entities; **subviews** get a back arrow
- **Your Home Assistant dashboards**, drawn natively:
  - every dashboard you can see (storage and YAML), the one Home Assistant opens first at the start
    (or the **start dashboard** of your choice in Settings)
  - **Home Assistant's Overview** when you haven't made your own (the "home" dashboard since
    2025.12, generated as its frontend does): a welcome, the entities you use most, the
    **summaries** (lights on, climate, security, media playing, maintenance, weather, energy; repairs
    and updates for admins), your **floors and areas** (each area opening its own page with its
    lights, climate, security, media players, scenes, devices and automations), and the Devices,
    Lights, Climate, Security, Maintenance and Media players pages; servers with the old Overview
    get its generated dashboard (by area, then by device)
  - **sections** views laid out like Home Assistant's on a phone: one column 8 px from the edges,
    24 px between sections, the **12-column grid** with rows of 56 px 8 px apart (two tiles side by
    side; `grid_options` columns and rows, and each card's own default and smallest size, as Home
    Assistant sizes them), the **badges** centred on top, the view's header card; **masonry**,
    **panel** and **sidebar** views as one column of cards 8 px apart; visibility rules of views,
    sections, cards and badges (state, numeric state, screen, user, time, and/or/not)
  - cards with Home Assistant's insides: **tile** (icon in a rounded square, name and state, with
    brightness, cover buttons and position, target temperature, HVAC and preset modes, fan speed,
    toggle and volume features; vertical tiles), **entities** (title, rows with the state on the
    right or a switch, section, divider, button, attribute, weblink, text, buttons and conditional
    rows, the header toggle), **button** (the big icon centred), **glance**, **heading** (title and
    subtitle styles, with entity and button badges), **entity**, **sensor** (with its graph),
    **gauge** (its arc with the value inside), **history graph**, **statistics graph**,
    **thermostat** (the **circular dial** with − and +, one target or low and high, dragged along the
    arc), **humidifier**, **light**, **media control**, **weather forecast**, **alarm panel** (with
    its code), **area** (picture and compact styles), **picture**, **picture entity**, **picture
    glance**, **markdown** (with templates, rendered and followed live by Home Assistant),
    **logbook**, **to-do list**, **calendar**, the Overview's **summary** cards, **grid**,
    **vertical and horizontal stack**, **conditional**, **entity filter**, and **web pages** (iframe,
    webpage) with a button to open them in the browser
  - Home Assistant's **icons** (its icon for each kind of entity and state, from the server, drawn
    with the Material Design Icons it uses) and **state colours**, names from the card or the entity,
    and taps as configured: tap, hold and double tap with toggle, more info, perform action,
    navigate (also to Home Assistant's other pages), open a link, Assist, none, and confirmations
  - **custom cards** HomeCtrl draws itself, with their options, defaults and taps (also inside
    stacks, grids and sections):
    - the **Bambu Lab cards** of ha-bambulab (`ha-bambulab-print_status-card` in its graphic,
      simple and minimal styles: the printer with progress, time left, end time, nozzle, bed and
      chamber temperatures, fans, the light, the door, humidity, the stage and the print's cover
      image laid over it; `print_control-card` with the speed, pause, resume and stop (asking
      first) and skip objects; `ams-card`, `ams-graphic-card` and `ams-gauge-card` with every
      tray's colour, type or name, remaining filament, the active tray, humidity and temperature;
      `spool-card`, `error-card` with the HMS and print errors, `skip_objects-card` and
      `filament-inventory-card`), finding the printer's and AMS's entities by device like the cards
    - the **Chromecast with Google TV remote** (`ccwgtv-remote-card`): the remote's d-pad, back,
      Assistant, home, mute, YouTube, Netflix, power, input and volume buttons, at its `scale`,
      calling the services you mapped to them
    - the **universal / Android TV remote** (`android-tv-card`, `universal-remote-card`): `rows`
      and columns of buttons, d-pad, circle pad, touchpad (swipe and tap), volume slider and
      buttons, number pads and app shortcuts, for the card's platforms (Android TV by default),
      with `custom_actions`, `remote_id`, `media_player_id`, `keyboard_id`, typing and search on
      the TV, hold to repeat and haptic feedback
    - the **vacuum map card** (`xiaomi-vacuum-map-card`, with the templates of its vacuum
      platforms, Tasshack's Dreame integration included): the map camera's picture, kept fresh,
      with its calibration; rooms tapped on the map (also from a Dreame map's rooms), zones drawn
      with a finger, a point to go to or clean, predefined zones, points and paths; repeats and the
      run button calling the platform's service; the start, pause, stop, return, locate, fan speed
      and the platform's menus (water volume, mop humidity, cleaning mode), and the status,
      battery and attribute tiles
  - other cards HomeCtrl can't draw (other custom cards, maps) become a tidy card with the entities
    they use
  - **live**: states as they change, and a dashboard changed in Home Assistant is fetched again; the
    last dashboards are kept per server, so they show at once, also offline
- **History**: graphs of the entities you pick, from an hour to 7 days
- **Energy**: today's grid use and return, solar, battery, gas and water, and your devices' use,
  from Home Assistant's energy settings
- **Media**: Home Assistant's media sources, folder by folder, played on the player you pick
- **To-do lists** and **Calendar** pages; **Map** lists people and places (and opens the map in
  the browser)
- **HomeCtrl's own layout** ("All entities", in the ⋮ menu; the whole of Home with "Use my Home
  Assistant dashboards" off): a hero with the lights that are on, open covers and locks, the weather and the
  connection; chips for **All**, **Favourites** and every **area**; tiles by area (by device inside an
area, like Home Assistant's generated dashboard) and by kind; hidden, configuration and diagnostic
entities left out as in Home Assistant, unless "Show hidden and diagnostic entities" is on.
  A tap on a tile's icon does the quick thing (toggle, open or close, lock or unlock, run, press,
  play or pause); a tap on the tile opens its details. Cameras, weather and media players get wide
  cards (live picture, temperature and forecast, artwork and playback)
- **Details** for every entity, as a bottom sheet laid out like Home Assistant's: close, the area
  and device above the name, the history button and a menu (favourite, activity); then the state in
  big letters and when it changed, and the **big control**: the tall **brightness slider** of a light
  (with its power, colour and colour temperature buttons and favourite colours), the tall **switch**,
  a fan's speed, a cover's or valve's position, the **circular thermostat** (with mode, preset, fan
  mode and swing buttons); sensors and the like get their state, history and activity; the
  **attributes** fold out at the bottom. Every control of each kind:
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
- **Search Home Assistant** (the ⋮ menu): every entity, searchable by name, id or area, filtered by
  kind; things that toggle have a switch right in the list
- **Favourites**: add from a searchable list, reorder, remove; they come first on Home
- **Assist**: talk to Home Assistant in sentences (its conversation API), with the agent of your choice
  and suggestions to start with
- **Activity** (Home Assistant's logbook): what happened, by day, for the last hour up to 7 days; for one entity from its details
- **Notifications** (Home Assistant's persistent notifications): read and dismiss, with a count in the drawer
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
`HOMECTRL_TAB=home|logbook|history|energy|media|todo|calendar|search|assist` opens a page of the
drawer, `HOMECTRL_DRAWER=1` opens the drawer, `HOMECTRL_SIZE=360x780` sets the window's size, `HOMECTRL_PAGE=you|settings|server|favourites|
notifications|entity/<id>|camera/<id>|logbook/<id>|quick/<id>|assist/<question>|add-server|app-lock|
dashboards|dashboard/<url_path>[/<view>]|dashboard/home/<view>|dashboard/#entities`
opens a screen (several with commas; the same targets work with `homectrl --open <target>` and
`homectrl://<target>`), `HOMECTRL_SCROLL=<px>` scrolls it, `HOMECTRL_DEBUG=1` logs (never secrets),
`HOMECTRL_SHOT=<prefix>` renders the window to `<prefix>-0.png`, … (`HOMECTRL_SHOT_PAGES` screens scrolled, after
`HOMECTRL_SHOT_AT` ms), lists anything wider than the window (and where the widgets of `HOMECTRL_SHOT_SIZES=<css class or type>,…` are) and quits (for checks on a PC, e.g. on GTK's
broadway backend).
Integration tests run against a local Home Assistant Core (`src/it.rs`); `it_dashboards` expects
test dashboards `test-sections`, `test-masonry` and `admin-only` (made with `lovelace/config/save`),
a YAML dashboard `yaml-test`, a sidebar order in the user's frontend data, and runs with
`XDG_CONFIG_HOME` in /tmp. `scripts/mdi.py` builds `data/mdi.tsv`, the Material Design Icons
bundled (Pictogrammers, Apache-2.0) from `@mdi/js`.

## Licence

GPL-3.0-only, like the other Ctrl apps. The bundled Material Design Icons (data/mdi.tsv) are
Pictogrammers' work under the Apache License 2.0.

The custom cards are native reimplementations of the work of their authors, whose designs, options
and behaviour they follow: the Bambu Lab cards by Greg Hesp and contributors
(greghesp/ha-bambulab-cards, ISC; shipped with ha-bambulab, MIT), the Chromecast with Google TV remote card by schilea
(schilea/ccwgtv-remote-card, MIT), the universal remote card by Nerwyn (Nerwyn/android-tv-card,
Apache-2.0) and the vacuum map card by Piotr Machowski
(PiotrMachowski/lovelace-xiaomi-vacuum-map-card, MIT), whose vacuum platform templates are bundled
in data/vacuum-platforms.json (MIT, Copyright (c) 2021 Piotr Machowski).

## Not possible on Phosh

There is no Android, so the companion app's Android-only parts don't exist here: no home-screen
widgets, quick-settings tiles or Android Auto; no Wear OS; no NFC tags; no location tracking or zone
enter/leave (postmarketOS phones have no shared location service HomeCtrl could rely on in the
background), and no sensors Android has but Linux doesn't expose (steps, activity, next alarm, Do not
disturb); notification commands meant for Android phones (`command_*`, `request_location_update`) are
ignored. There is no web view: your dashboards are drawn natively, but **custom cards** (JavaScript
add-ons to Home Assistant's web interface, such as Mushroom or button-card) other than the ones listed
above (whose `card_mod` styles, editors and the Bambu Lab cards' printer photos, popups for
changing filament and print history aren't there either; the printer is drawn instead) and **web content**
(iframe and webpage cards, which open in the browser instead) aren't rendered, **maps** aren't drawn
(their people and places are listed), dashboard **themes** and card-mod styles aren't applied, a few
newer card types show as a list of their entities and newer tile features are left out (the details
sheet has every control), and Home Assistant's settings pages and add-ons aren't shown (Settings, add-ons and custom panels
open in the browser). The Map page lists people and places instead of drawing a map, Energy shows
today's totals rather than Home Assistant's energy graphs, and dashboard editing stays in Home
Assistant. The drawer and top bar follow Home Assistant's layout, but keep the Ctrl colours, the
system fonts and rounder cards, so HomeCtrl still looks like a Ctrl app; there is no floating tab bar
(Home Assistant has none). Assist
takes typed sentences only: Phosh has no system speech recogniser. Camera streams use Home
Assistant's MJPEG proxy, not WebRTC or HLS. Notifications can't be hidden from the lock screen by
the app itself (use "Private notifications" with the app lock), and the window can't be hidden from
screenshots or the app switcher.
