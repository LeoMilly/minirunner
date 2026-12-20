# Read-only Mac and MiniRunner status

This is a separate companion, off by default. It is not bundled into the MiniRunner DMG. The [Mac reader](bridge.py) serves only the [dashboard](index.html) and an allowlisted status response. It never starts MiniRunner, calls GitHub, queries Docker or changes settings. TailRemote is optional [browser remote desktop](https://tailremote.com/download) and is unnecessary for status. Do not enable remote control to use this solution.

## What the readings mean

- Mac response time, one-minute load average, logical CPU count and free home-volume space come from the reader itself. Load is a scheduler metric, not CPU percent.
- CPU and RAM percentages, busy, idle and free slots, current limit, maximum, pause, drain and error indicator come from the supervisor's [snapshot](../crates/minirunner-core/src/engine.rs) under `~/Library/Application Support/MiniRunner/work/snapshot.json`. No configuration, repository names, jobs, raw errors, account details, credentials, logs or filesystem paths are returned. This covers MiniRunner, not the independent Actions listener.
- Queue readings are optional. They include the local queue and running and queued GitHub and Blacksmith jobs for the connected repositories. The oldest scan must be at most 60 seconds old. An incomplete or missing scan hides the readings. Only timestamps and counts leave the Mac.
- Missing, invalid or future runner samples are unknown. Samples older than 120 seconds are stale. The supervisor can wait without publishing before onboarding. A fresh sample establishes a recent supervisor observation, not GitHub connectivity or a guaranteed healthy job.
- The web dashboard uses Korean or English based on browser language. It checks every 30 seconds while visible. After 90 seconds without a fresh Mac response, the Mac reading is stale and runner state is unknown. A network error with the browser offline is labeled Offline. A failed request while the client appears online is Unreachable. Neither proves the Mac is powered off. Authorization failures clear the previous reading.
- Native views are timestamped snapshots. iOS requests a refresh around 15 minutes and supplies a stale timeline entry. [WidgetKit controls actual delivery](https://developer.apple.com/documentation/widgetkit/keeping-a-widget-up-to-date). The Android widget requests a [30-minute interval](https://developer.android.com/develop/ui/views/appwidgets/advanced) and shows an as-of time. Energy policies and VPN availability can delay both. For an immediate check, open the app and refresh. Native clients use English and require iOS 17+ or Android 8+. They accept a full two-label MagicDNS hostname ending in .ts.net without a scheme, path, port or token.
- This is a small personal-network utility. It has no push alerts, remote controls, job logs, credential setup, auto-start or public mode.

## Temporary browser check

Use this optional foreground check for one specific MacBook and one specific iPhone owned by the Mac mini's Tailscale user. It works without changing the tailnet, issuing an HTTPS certificate, configuring Serve or installing mobile apps. It uses HTTP inside the [encrypted Tailscale tunnel](https://tailscale.com/docs/concepts/tailscale-encryption). It is for browsers only. Do not use it when policy requires application-layer HTTPS.

1. In the Tailscale app, verify the MacBook and iPhone names and copy their Tailscale IPv4 addresses. Only the standalone macOS Tailscale app with a running tunnel is supported.
2. From the project root run `python3 -B status/device_check.py --peers MACBOOK_IP IPHONE_IP` with both addresses replaced. Add `--verify-only` to check the devices and tunnel without opening a port. The reader checks the device IDs, account and addresses against the local Tailscale client. It binds port 8765 only to the Mac's Tailscale IPv4 address and the matching tunnel interface. It rechecks each peer at connection time and rejects other devices, tagged nodes, unmatched hosts and cross-site requests.
3. With Tailscale connected, enter the printed HTTP address directly in Safari on both clients. Confirm the Mac reports a response. Before MiniRunner onboarding, the runner will usually be unknown. A tunnel ping alone cannot confirm a browser response.
4. The reader closes after responding to `/status` on both devices or after 15 minutes. Ctrl-C stops it earlier. Reports printed to the terminal contain device platforms, not job or account data. A successful response does not confirm the layout on the physical screen.

## Persistent HTTPS setup after approval

The following steps have **not** been performed. The apps and widget are optional. The same browser address works on all three devices.

1. Arrange an approved private tailnet with HTTPS, MagicDNS and access rules limiting the Mac's HTTPS port to the intended clients. Choose the exact human Tailscale login allowed by the bridge. Tagged nodes without a user login are denied. Confirm no prior Serve or Funnel rule conflicts with port 443 or the root path. Do not expose this through Funnel or a public proxy. Tailscale HTTPS issuance can publish the hostname in certificate transparency logs.
2. On the Mac mini, from the project root, start the following foreground process as the same macOS user as MiniRunner. Replace the example login before running. Use the operating system's Python 3 with the standard library.

```sh
python3 -B status/bridge.py --serve --allow-login 'YOUR_APPROVED_TAILSCALE_LOGIN'
```

3. In another Terminal window use the approved [Tailscale CLI](https://tailscale.com/kb/1242/tailscale-serve). If it is not on PATH, the standalone Mac app's CLI is normally `/Applications/Tailscale.app/Contents/MacOS/Tailscale`. Check existing rules with `tailscale serve status`. Only if the root HTTPS listener is free and authorized, run:

```sh
tailscale serve --https=443 http://127.0.0.1:8765
```

Leave both processes in the foreground. The bridge trusts only the [identity header added by Serve](https://tailscale.com/kb/1312/serve) and a single matching login. It binds only to IPv4 loopback. **Any process on this same Mac could supply that header.** Only use on a trusted host, including trusted native CI jobs. An organization requiring stronger machine-local isolation should not activate this design. Never forward the raw snapshot directory or bind the reader to a LAN address.

4. **MacBook and phones** — visit the HTTPS root URL printed by Serve in a browser on the authorized network. Verify a Mac response, expected runner freshness and denial from an unauthorized identity before relying on it. No MiniRunner credentials are needed to view independent Mac status. Do not finish GitHub onboarding solely to test this.
5. **iPhone widget** — open [MiniStatus.xcodeproj](ios/MiniStatus.xcodeproj) in Xcode. Set the project's `STATUS_BUNDLE_ID` to an approved unique bundle identifier. Assign your existing signing team to both the MiniStatus and StatusWidget targets. Use the MiniStatus scheme to build and install only after device/signing approval. Enter the Mac hostname in the app and tap Refresh. Add the medium MiniRunner Status widget on the Home Screen. Long-press it, choose Edit Widget, and enter the same hostname. The app and widget configure independently, avoiding a shared Keychain or app group.
6. **Android widget** — the supplied APK is unsigned. Use an approved signing process and existing key before installation. With an approved JDK 21, Android SDK 36 and build-tools 36.0.0 already available, set `JAVA_HOME` and `ANDROID_HOME`. From the project root, run `bash status/android/build.sh "/absolute/path/to/new-output"`. Sign the aligned `MiniStatus-unsigned.apk` through your trusted release process and verify the signature before device installation. Enter the same hostname, tap Check and update widget, then add MiniRunner Status from the phone's widget picker. Tapping the widget opens the app.
7. **Stop** — use Ctrl-C in the foreground Serve window and then the bridge window. Check `tailscale serve status` to confirm the temporary listener is gone. Do not reset other services.

## Tests with no server or external calls

With the existing Swift toolchain, Node, Python and a JDK configured, run `bash status/test.sh` from the repository root. Tests use temporary snapshots, a simulated browser clock and mocked responses. Builds have no external package dependencies. Device signing, physical-device layouts, VPN reachability, identity propagation, background refresh schedules and actual widget lifecycle require later acceptance testing.
