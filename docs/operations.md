[← MiniRunner](../README.md)

# Operations

The Rust core lives in `crates/minirunner-core`. `crates/minirunner-host` installs Colima, checks the machine, and runs the supervisor. `crates/minirunner` is the CLI and the Rune dashboard. Closing the window leaves the menu bar running. The Rune dashboard starts a separate CLI supervisor. Quitting Rune leaves it running. Use `minirunner stop` to drain it or `minirunner start` to run it in the foreground. The Tauri build still runs its own supervisor. Only one supervisor may own the work directory at a time.

## Mac

- Apple silicon Mac, macOS 12 or newer. Worker memory is capped from this machine's RAM.
- Colima for Linux runners. Docker Desktop or OrbStack also work if they are already running. `minirunner install` or the setup window can install and start Colima.
- A private GitHub repository or organization. MiniRunner rejects public repositories
- A GitHub App (organization → Actions variables, self-hosted runners, and billing) or a fine-grained PAT with the same rights

Linux containers use up to `container_memory_gb × max_concurrent`. The default is 6 GB × 2. The host measures available RAM, which already excludes memory the OS and other apps hold, leaves 1 GB unused, and rejects a product above that. While MiniRunner is running it starts another worker only when that much memory is still available. `min_idle` is how many warm runners stay up. `max_idle` is the ceiling. `max_concurrent` is the hard cap. Node builds get `NODE_OPTIONS=--max-old-space-size`.

## Configure

The file is `~/.config/minirunner/config.toml`. The first launch writes the defaults. Secrets never go in that file. The PAT and the GitHub App private key go to the macOS Keychain (`com.minirunner.app`, accounts `github_pat` and `github_app_private_key`). App id and installation id are not secret and stay in the config.

```toml
[github]
scope = "org" # "repo" | "org"
target = "your-org-or-repo"
auth_mode = "github_app" # "github_app" | "pat"

[runners]
os_mode = "linux" # "linux" | "macos" | "both"
linux_runtime = "colima" # "colima" | "docker" | "orbstack"
max_concurrent = 2
container_memory_gb = 6
min_idle = 1
max_idle = 2
node_max_old_space_mb = 4096
```

Scaling pauses new work after three high samples (CPU at or above 80%, or memory pressure at `warn`). Free disk under 12 GB stops new workers immediately. The cache keeps pnpm, npm, Yarn, `.next`, Cargo, Go, pip, DerivedData, Homebrew, CocoaPods, and SPM under `~/Library/Application Support/MiniRunner/cache`, and deletes `_work` when a job ends. Entries older than 14 days, over 30 GB, or sitting on a volume with under 25 GB free are evicted oldest-first. Paths used by a running job stay.

## Routing

`MINIRUNNER_STATE` is a JSON object:

```json
{"free_slots":1,"mac_label":"minirunner-linux","overflow_label":"ubuntu-latest","updated_at":0}
```

The app pushes it when free slots or the overflow label change, and again every 120 seconds. Overflow uses the `github_free` provider while included minutes stay under `monthly_cap_percent` (default 80). At the cap it uses the next `label` provider, such as Blacksmith. Those providers need no API key. A stale value can still supply the overflow label. Missing or unreadable state uses the fallback in the workflow.

Copy the route job from the Router tab, or start from [`examples/ci-workflow.yml`](../examples/ci-workflow.yml). The job reads `vars.MINIRUNNER_STATE` and the build job uses `runs-on: ${{ needs.route.outputs.runner }}`.

## Build

```bash
cargo build -p minirunner-app --release
./target/release/minirunner status
./target/release/minirunner install
./target/release/minirunner
```

`cargo test -p minirunner-core` runs the core on Linux and on a Mac. `minirunner install` and `minirunner status` do not open a window. `minirunner` opens the Rune menu bar app.

In the Tauri build, use the setup wizard or the Overview tab to enable auto-restart. The toggle writes `~/Library/LaunchAgents/com.minirunner.app.plist` with `KeepAlive`, `RunAtLoad`, and a 5 second `ThrottleInterval`, then runs `launchctl bootstrap`. Turning it off boots the job out and deletes the plist. `onboarding_completed` stays false until that wizard finishes. Older config files that omit the key still load.

The same plist can be installed by hand:

```bash
cp resources/com.minirunner.app.plist ~/Library/LaunchAgents/
launchctl bootstrap gui/$UID ~/Library/LaunchAgents/com.minirunner.app.plist
```

`KeepAlive` and `RunAtLoad` bring it back within a few seconds. Install the `.app` at `/Applications/MiniRunner.app` first. The release workflow uploads a DMG artifact. Set `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, and `APPLE_SIGNING_IDENTITY` on the repository when you want the workflow to sign it.

## Runner operations

Complete onboarding before starting workers. Use trusted private repositories. Organization mode requires a private-only default runner group or a private-only group named `MiniRunner` with public repositories disabled. Pause and drain before changing targets, credentials, Docker contexts or labels.

Linux uses the official runner image pinned by digest. Keep that digest up to date. Install any build tools your workflow needs. Repository caches are separated by repository and OS. Organization workers use disposable caches. Native macOS requires an unpacked runner under `~/.local/share/minirunner/actions-runner`. Each worker gets a separate copy and HOME, but native jobs still run as the logged-in OS user. Use a dedicated account and machine for trusted workloads.

Only an online, idle GitHub runner counts as free. A routing variable is a snapshot and cannot reserve a slot across simultaneous workflow runs. The monthly compute amount uses GitHub's reported net charges for Actions minutes when available. Repository mode does not retrieve organization billing.

### Opt-in tests

Use Docker Desktop on an ARM64 Mac. The first command checks mounts and job hooks without network access inside the container. For the live test, copy [the smoke workflow](../examples/smoke.yml) to `.github/workflows/smoke.yml` on the default branch of a dedicated private repository. The GitHub CLI account needs permissions to manage runners, dispatch workflows and write Actions variables. The test replaces `MINIRUNNER_STATE`, runs a real job, simulates a supervisor restart during drain and verifies cleanup. It prints the temporary directory for diagnostics if interrupted.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
