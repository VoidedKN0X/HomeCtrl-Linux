# HomeCtrl for Linux phones: development

Notes for building and checking HomeCtrl; the user-facing description is in README.md.

Test and debug hooks (`HOMECTRL_*` environment variables, `CTRL_BLUR*`, the frame-time
measurement and any test-only options) exist only in builds with the `testhooks` cargo feature,
which is off by default and never used by `scripts/build-phone.sh --release` or
`scripts/make-release.sh`. Build a test binary with
`scripts/build-phone.sh --release --features testhooks`.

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
bundled (Pictogrammers, Apache-2.0) from `@mdi/js` 7.4.47; a test checks that every icon name the code and data use is bundled.

### Long runs and large text (test builds)

`HOMECTRL_TEST_SOAK=5` goes back to the first screen and opens the next screen every 5 s, round and round
(`HOMECTRL_TEST_SOAK_ONLY=a,b` only those steps; `blank` is a plain page to compare with), to watch memory,
threads and file descriptors over 10 minutes. `HOMECTRL_TEST_FONT=1.25` or `CTRL_FONT_SCALE=1.25` scales text
like the system's text size and prints `TEST overflow` lines for anything wider than the window.
`CTRL_TEST_RELEASE=1` reports whether closed screens are freed (release.rs; `=0` keeps their handlers).
`HOMECTRL_TEST_CLOSE=<secs>` closes the window after that long (to measure the app hidden or quitting).
`HOMECTRL_TEST_FRAMES=12` scrolls the longest visible list for 4 s after 12 s and prints the frame times.
Run these in a private headless phoc (WLR_BACKENDS=headless, temp HOME/XDG, private D-Bus, throwaway keyring).

## Releases

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.
