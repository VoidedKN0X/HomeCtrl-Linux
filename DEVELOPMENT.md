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
`HOMECTRL_SIZE=360x780` sets the window's size, `HOMECTRL_PAGE=you|settings|server|add-server|signin|
app-lock|entity/<id>|dashboard/<url_path>[/<view>]|notifications|config` opens a screen or a page of
Home Assistant (several with commas; the same targets work with `homectrl --open <target>` and
`homectrl://<target>`), `HOMECTRL_DEBUG=1` logs (never secrets; the shell logs the kind of every message
of Home Assistant's page and how long the first page took).

The shell: `src/web.rs` holds the rules (which addresses are the server, the sign-in's callback, the
external-auth and external-bus messages, where links open, the content filter) with their tests;
`src/ui/shell.rs` is the WebKitGTK page (a `NetworkSession` per server under
`~/.local/share/homectrl/web/<id>`, the `externalAppV2` object injected into the top frame of the
server's pages only, with a per-view secret on every message); the sign-in page is in `src/ui/signin.rs`.
Integration tests run against a local Home Assistant Core (`src/it.rs`, `HOMECTRL_IT_URL` and friends).
The web view itself is checked on a phone against a Home Assistant Core with the demo integration.

### Long runs and large text (test builds)

`HOMECTRL_TEST_SOAK=5` goes back to the first screen and opens the next screen every 5 s, round and round
(`HOMECTRL_TEST_SOAK_ONLY=a,b` only those steps; `blank` is a plain page to compare with), to watch memory,
threads and file descriptors over 10 minutes. `HOMECTRL_TEST_FONT=1.25` or `CTRL_FONT_SCALE=1.25` scales text
like the system's text size and prints `TEST overflow` lines for anything wider than the window.
`CTRL_TEST_RELEASE=1` reports whether closed screens are freed (release.rs; `=0` keeps their handlers).
`HOMECTRL_TEST_CLOSE=<secs>` closes the window after that long (to measure the app hidden or quitting).
Run these in a private headless phoc (WLR_BACKENDS=headless, temp HOME/XDG, private D-Bus, throwaway keyring).

## Releases

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.
