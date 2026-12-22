# Security policy

Thank you for helping keep HomeCtrl for Linux and its users safe.

## Reporting a problem

**Please don't report security problems in a public issue.** Report them privately instead:

1. Go to the [Security tab](https://github.com/VoidedKN0X/HomeCtrl-Linux/security) of this repo.
2. Click **Report a vulnerability** and describe what you found, how to reproduce it, and which version of HomeCtrl you used.

Only the maintainer can see the report. I'll reply as soon as I can, work on a fix, and credit you in the release notes if you'd like.

## Supported versions

Only the latest release gets security fixes. Please update before reporting, and check the [releases](https://github.com/VoidedKN0X/HomeCtrl-Linux/releases) to see whether it's already fixed.

## What counts

HomeCtrl has no server of its own and no analytics. These count:

- Any way for HomeCtrl to send your data, sign-ins or keys anywhere other than the servers and services you set up or that the app is for
- A password, token or key ending up in a log, a settings backup, the clipboard or a file outside the keyring and the app's encrypted files
- A server's answer, a file or a link that makes HomeCtrl contact another host, run code, write outside its own folders or crash in a way that could be abused
- A page that isn't one of your server's two addresses filling HomeCtrl's window, receiving an access token, or being listened to by HomeCtrl; the same for a frame embedded in your server's pages
- A page getting the camera or the microphone without HomeCtrl asking you, or the location at all
- A self-signed certificate that the web view accepts without it being exactly the one you confirmed
- What Home Assistant's pages stored for a server still being there after you signed out of it
- Ways around the app lock, or weaknesses in how the PIN protects what it protects
- Another program's data or settings being changed by HomeCtrl when you didn't ask for it

Not a finding: what your own dashboards embed from other websites is loaded by the web view, without your sign-in. The web view is the system's WebKitGTK, which the system updates.

One limit of every Linux phone app is known and not a finding: programs that run as you can read your keyring and your files. HomeCtrl protects against copied files, a lost phone and other people holding the phone, not against malware running in your own session.

## How releases are protected

Every release is built from this repo by GitHub Actions, with a locked dependency list (`Cargo.lock`), and comes with a SHA-256 file and a signed build record (GitHub artifact attestation). The [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) only packages a release whose build record names this repo and the shared release workflow, and signs its package index with its own key.
