# HomeCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/HomeCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/HomeCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/HomeCtrl-Linux?label=release)](https://github.com/VoidedKN0X/HomeCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

Your whole [Home Assistant](https://www.home-assistant.io) in a native app for Linux phones (postmarketOS,
Alpine, Phosh): every dashboard and card, settings, add-ons and automations, with a sign-in kept in the
keyring, an app lock and Home Assistant's notifications. Part of the Ctrl series by VKNXWorks.

Since 1.1 HomeCtrl no longer redraws a part of Home Assistant itself: it shows Home Assistant's own pages,
straight from your server, in a locked-down web view (WebKitGTK) inside a native shell written in Rust with
GTK4 and libadwaita. That is how everything Home Assistant can do is there, and stays there when Home
Assistant gets new features.

## Screenshots

<p>
  <img src="data/screenshots/1-overview.png" width="200" alt="Your Home Assistant dashboards, as they are">
  <img src="data/screenshots/2-light.png" width="200" alt="Controlling a light">
  <img src="data/screenshots/3-menu.png" width="200" alt="All of Home Assistant's settings">
</p>

## Features

- **All of Home Assistant:** your dashboards with every card (also custom cards from HACS such as Mushroom,
  button-card or the Bambu Lab cards, `card_mod` styles and themes), the details of every entity, cameras
  with their live streams, Energy with its graphs, the Map, Activity, History, Media, To-do lists,
  Calendar, Assist, and all of Settings: devices, automations, scripts, add-ons, backups, users, developer
  tools. Editing dashboards works too.
- **Feels like an app, not a browser:** no address bar, no login page after the first sign-in, a start
  screen in the colour of your Home Assistant theme instead of a white flash, haptics where Home Assistant
  asks for them, and the page stays loaded while HomeCtrl is locked or in the background.
- **Sign in once**, on Home Assistant's own sign-in page inside HomeCtrl (password, two-factor codes), or
  with a **long-lived access token**. HomeCtrl keeps the sign-in in the keyring (sealed with the app
  lock's PIN when that is on), refreshes it by itself and hands Home Assistant's pages a short-lived access
  token when they ask. The pages never store your sign-in.
- **Several servers**, each with a **local and a remote address**: both are tried when HomeCtrl starts,
  the local one wins when it answers, and HomeCtrl moves to the other one when one stops answering. Every
  server has its own separate storage for its pages.
- **Self-signed certificates** are trusted only after you confirm their SHA-256 fingerprint, and only for
  that server; a changed certificate is refused, also inside the web view.
- **Locked down:** only your server's two addresses can fill the window, talk to HomeCtrl or get your
  sign-in. Links to other websites open in your browser. What your own dashboards embed from elsewhere (a
  picture, a web page card, a custom card's files) loads without your sign-in and without access to
  HomeCtrl. Plain `http://` only loads from addresses on your own network; tracking prevention is on and
  other sites' frames get no cookies.
- **Files:** downloads from Home Assistant (backups, logs, snapshots) are saved in your Downloads folder;
  uploads use the system's file chooser. The camera and the microphone are only offered when a page of your
  Home Assistant asks for them, and HomeCtrl asks you first, each time.
- **In the background**, opt-in per server: Home Assistant's notifications as phone notifications, events of
  the types you choose, this phone as a notify target (`notify.mobile_app_<name>`, over Home Assistant's
  WebSocket push channel, with action buttons) and battery sensors.
- **Easy on the battery:** when HomeCtrl is out of sight, Home Assistant's page closes its connection a few
  seconds later; nothing runs until you come back, unless you turned notifications or sensors on for a
  server.
- **Desktop actions** (long-press the icon): Notifications, Home Assistant's settings; and `homectrl://`
  links (`homectrl://entity/light.kitchen`, `homectrl://dashboard/lovelace/1`).
- **Short vibrations** when you flip a switch or type your PIN in HomeCtrl's own screens, and where Home
  Assistant's pages ask for them; a firmer one after a wrong PIN. They follow the phone's own feedback
  setting (feedbackd): on silent nothing vibrates. The app has no switch of its own for them.
- **App lock** with a PIN and optional fingerprint, private notifications, settings backup, and English,
  Dutch, French and German for HomeCtrl's own screens (Home Assistant's pages use the language of your
  Home Assistant profile).

HomeCtrl's own screens (servers, notifications, app lock, backup) are behind **Settings › Companion app** in
Home Assistant's pages and behind a long-press on HomeCtrl's icon. When Home Assistant can't be reached,
HomeCtrl's own page says why and has a button to them.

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
sudo apk add gtk4.0 libadwaita gnome-keyring webkit2gtk-6.0
tar -xzf HomeCtrl-Linux-<version>-aarch64-alpine.tar.gz
cd HomeCtrl-Linux-<version>-aarch64-alpine && sh install.sh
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

HomeCtrl has no server of its own and no analytics. It only talks to the servers you set up, and sends your data, sign-ins and keys nowhere else.

**What the web view may load.** The page that fills the window is always your own server, on one of
the two addresses you gave; only those pages can talk to HomeCtrl and only they are handed an access token.
Anything else that tries to fill the window opens in your browser instead. Your dashboards may embed things
from other places (a picture from the internet, a web page card, the files of a custom card, map tiles on
the Map page): the web view fetches those as any browser would, without your sign-in, and they can't reach
HomeCtrl. If you don't want any outside request, don't use cards that embed outside content.

What Home Assistant's pages keep on the phone (their cache, your sidebar and theme choices) sits in a folder
of its own per server under `~/.local/share/homectrl/web/`, readable only by you. Signing out (also with
"Log out" in Home Assistant's profile) revokes the sign-in in Home Assistant, removes it from the keyring
and deletes that folder.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/HomeCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## Not possible on Phosh, and what changed in 1.1

There is no Android, so the companion app's Android-only parts don't exist here: no home-screen
widgets, quick-settings tiles or Android Auto; no Wear OS; no NFC tags, Matter or Thread set-up or
barcode scanning; no location tracking or zone enter/leave, and no sensors Android has but Linux doesn't
expose; notification commands meant for Android phones (`command_*`, `request_location_update`) are
ignored.

HomeCtrl needs your server to show anything but its own pages (1.0 could show the last dashboards
offline). HomeCtrl's own "by area" layout with its favourites list, the natively drawn dashboards and
custom cards and the separate typed Assist screen of 1.0 are gone: Home Assistant's own Overview,
favourites and Assist take their place. Assist by voice and two-way camera audio need a page over
`https://` and WebKitGTK's media support on the phone. Opening takes a moment longer than 1.0 did, and
HomeCtrl uses more memory: Home Assistant's pages are large. Notifications can't be hidden from the lock screen by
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

GPL-3.0-only, like the other Ctrl apps.

HomeCtrl 1.0 drew some custom cards itself. Home Assistant's own pages show them now, but parts of
that work are still in this repo (styles in data/style.css, and data/vacuum-platforms.json). They
follow the designs, options and behaviour of these authors' work: the Bambu Lab cards by Greg Hesp
and contributors (greghesp/ha-bambulab-cards, ISC; shipped with ha-bambulab, MIT), the Chromecast
with Google TV remote card by schilea (schilea/ccwgtv-remote-card, MIT), the universal remote card
by Nerwyn (Nerwyn/android-tv-card, Apache-2.0) and the vacuum map card by Piotr Machowski
(PiotrMachowski/lovelace-xiaomi-vacuum-map-card, MIT), whose vacuum platform templates are in
data/vacuum-platforms.json (MIT, Copyright (c) 2021 Piotr Machowski).
