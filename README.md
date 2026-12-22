# HomeCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/HomeCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/HomeCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/HomeCtrl-Linux?label=release)](https://github.com/VoidedKN0X/HomeCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

A native [Home Assistant](https://www.home-assistant.io) app for Linux phones (postmarketOS, Alpine,
Phosh), in Rust with GTK4 and libadwaita. Part of the Ctrl series by VKNXWorks, with the series'
"Ctrl Tonal" look in HomeCtrl's own cyan. No web view: every screen is native.

## Screenshots

<p>
  <img src="data/screenshots/1-overview.png" width="200" alt="Overview: summaries and areas">
  <img src="data/screenshots/2-light.png" width="200" alt="Controlling a light">
  <img src="data/screenshots/3-menu.png" width="200" alt="Dashboards, map, energy, history and more">
</p>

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
- **Theme**: System, Light, Dark or Pure black; colour from the phone's accent
- **English, Dutch, French and German**, following the phone's language
- **Desktop actions** (long-press in the app grid): Assist, Search entities, Favourites, Notifications;
  and `homectrl://` links (`homectrl://entity/light.kitchen`), which HomeCtrl can be the default for

## A safer sign-in

- **Use a Home Assistant user that isn't an administrator** for the phone when you can: HomeCtrl then can
  switch and read what that user may, and a lost phone can't change your Home Assistant's settings,
  add-ons or users. (Some admin-only pages, like updates and repairs, stay empty for such a user.)
- **Plain `http://` only works for an address on your home network** (`homeassistant.local`, a private
  address). A new address on the internet needs `https://`; one you saved before keeps working.

## Install

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add homectrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

On the phone (postmarketOS / Alpine edge, aarch64):

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring
tar -xzf HomeCtrl-Linux-1.0.0-aarch64-alpine.tar.gz
cd HomeCtrl-Linux-1.0.0-aarch64-alpine && sh install.sh
```

UPower (battery sensors) and fprintd (fingerprint unlock) are used when they're there.

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum HomeCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify HomeCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/HomeCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

HomeCtrl has no server of its own and no analytics. It only talks to the servers and services you set up or that the app is for, and sends your data, sign-ins and keys nowhere else.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/HomeCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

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

## Development

Building from source and testing: [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

HomeCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/HomeCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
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
| **HomeCtrl** (this app) | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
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

GPL-3.0-only, like the other Ctrl apps. The bundled Material Design Icons (data/mdi.tsv) are
Pictogrammers' work under the Apache License 2.0.

The custom cards are native reimplementations of the work of their authors, whose designs, options
and behaviour they follow: the Bambu Lab cards by Greg Hesp and contributors
(greghesp/ha-bambulab-cards, ISC; shipped with ha-bambulab, MIT), the Chromecast with Google TV remote card by schilea
(schilea/ccwgtv-remote-card, MIT), the universal remote card by Nerwyn (Nerwyn/android-tv-card,
Apache-2.0) and the vacuum map card by Piotr Machowski
(PiotrMachowski/lovelace-xiaomi-vacuum-map-card, MIT), whose vacuum platform templates are bundled
in data/vacuum-platforms.json (MIT, Copyright (c) 2021 Piotr Machowski).
