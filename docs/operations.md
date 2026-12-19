[← MiniRunner](../README.md)

# Operations

## Build

Use stable Rust and Xcode Command Line Tools on an Apple silicon Mac. Run from the repository root.

```sh
cargo test --locked --workspace
cargo build --locked --release -p minirunner-app
rustup target add aarch64-apple-darwin
scripts/package-macos.sh
```

The installer is `target/aarch64-apple-darwin/release/MiniRunner-arm64.dmg`. Signing defaults to ad hoc. For Developer ID signing, set `APPLE_SIGNING_IDENTITY`. The [release workflow](../.github/workflows/release-macos.yml) also needs the base64-encoded P12 in `APPLE_CERTIFICATE` and its password in `APPLE_CERTIFICATE_PASSWORD`. The script does not notarize the app.

Run [scripts/capture-rune.sh](../scripts/capture-rune.sh) to regenerate the seven README images with the debug build and sample data.

## Configure

Open the Rune app and complete setup with a private repository and a fine-grained PAT. For an organization, set `scope = "org"` and `target` to the organization login under `[github]`. Grant access to self-hosted runners and Actions variables. Credentials live in macOS Keychain under `com.minirunner.app` (accounts `github_pat` and `github_app_private_key`). GitHub App authentication also requires `auth_mode = "github_app"`, `app_id` and `installation_id` in that section.

To switch runtimes, pause, wait for active jobs, quit the dashboard and stop the supervisor. Edit the existing section in `~/.config/minirunner/config.toml` before restarting. Replace unsupported runtime values with `colima` (default) or `docker` (Docker Desktop). Start the selected runtime first. MiniRunner uses the `colima` or `desktop-linux` Docker context explicitly.

```toml
[runners]
linux_runtime = "colima" # colima | docker
os_mode = "linux" # linux | macos | both
max_concurrent = 2
container_memory_gb = 6
min_idle = 1
max_idle = 2
```

Budget for up to 12 GB of container memory with these settings. Reduce concurrency or memory if the Mac lacks headroom. The idle pool stays between the configured limits when resources allow. Shared caches live under `~/Library/Application Support/MiniRunner/cache`.

## Supervisor

The menu bar app starts a separate Rust supervisor. Quitting the app leaves it running. Check status, stop it to drain workers, or start it in the foreground with the corresponding command.

```sh
./target/release/minirunner status
./target/release/minirunner stop
./target/release/minirunner start
```

For optional login startup, install the app in Applications and copy [the LaunchAgent](../resources/com.minirunner.app.plist) into `~/Library/LaunchAgents/` before your next login. Its KeepAlive setting relaunches the app on exit.

## Routing

The [basic example](../examples/ci-workflow.yml) waits for local runners. Every 10 seconds by default, MiniRunner reserves 1 GB of available RAM and divides the remainder by the per-worker budget. CPU capacity drops in steps as utilization approaches 80%. Three consecutive high samples pause admissions and three healthy samples resume them. Running jobs can temporarily exceed the new limit.

The [Router example](../examples/router-workflow.yml) schedules on the Mac and waits if it is offline. Each run splits `JOB_COUNT` independent shards (1–256). It uses matching idle slots in fresh `MINIRUNNER_STATE` first, then up to `MINIRUNNER_GITHUB_SLOTS` GitHub jobs per batch (default 1, zero disables). Remaining jobs use Blacksmith only with `MINIRUNNER_BLACKSMITH=true`, otherwise they queue locally.

MiniRunner polls the owner's [monthly usage summary](https://docs.github.com/en/rest/billing/usage) every two minutes. Grant Plan read for individuals or Administration read for organizations. Failed reads, data over five minutes old, a new UTC month or insufficient headroom disable GitHub hosting. Only a job count and check timestamp are added to the routing variable.

From the [GitHub Free $12 monthly allowance](https://docs.github.com/en/billing/reference/product-usage-included), subtract gross Actions usage and a $0.60 reserve. Each standard Linux x64 job is budgeted for 31 minutes at [$0.006 per minute](https://docs.github.com/en/billing/reference/actions-runner-pricing) with a 30-minute timeout. Shared billing, reporting delays and concurrent runs can invalidate estimates. Configure a GitHub Actions budget with stop usage enabled to block overages. Test locally with `python3 scripts/test-router.py`.

## Runner operations

Complete onboarding before starting workers. Use trusted private repositories. Organization mode requires a private-only default runner group or a private-only group named `MiniRunner` with public repositories disabled. Pause and drain before changing targets, credentials, Docker contexts or labels.

Linux uses the official runner image pinned by digest. Keep that digest up to date. Install any build tools your workflow needs. Repository caches are separated by repository and OS. Organization workers use disposable caches. Native macOS requires an unpacked runner under `~/.local/share/minirunner/actions-runner`. Each worker gets a separate copy and HOME, but native jobs still run as the logged-in OS user. Use a dedicated account and machine for trusted workloads.

Only an online, idle GitHub runner counts as free. A routing variable is a snapshot and cannot reserve a slot across simultaneous workflow runs. The monthly compute amount uses GitHub's reported net charges for Actions minutes when available.

### Opt-in tests

Use Docker Desktop on an ARM64 Mac. The first command checks mounts and job hooks without network access inside the container. For the live test, copy [the smoke workflow](../examples/smoke.yml) to `.github/workflows/smoke.yml` on the default branch of a dedicated private repository. The GitHub CLI account needs permissions to manage runners, dispatch workflows and write Actions variables. The test replaces `MINIRUNNER_STATE`, runs a real job, simulates a supervisor restart during drain and verifies cleanup. It prints the temporary directory for diagnostics if interrupted.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
