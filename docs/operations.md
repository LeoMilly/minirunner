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

The installer is `target/aarch64-apple-darwin/release/MiniRunner-arm64.dmg`. Signing defaults to ad hoc. For Developer ID signing, set `APPLE_SIGNING_IDENTITY`. The [release workflow](../.github/workflows/release-macos.yml) also needs the base64-encoded P12 in `APPLE_CERTIFICATE` and its password in `APPLE_CERTIFICATE_PASSWORD`. Pull requests use ad hoc signing. Set `MINIRUNNER_DMG_PATH` to a separate destination to preserve the previous DMG.

**Apple notarization is opt-in.** The default build and CI do not submit a file to the notary service. After approval, set a Developer ID Application identity and run `scripts/package-macos.sh --notarize PROFILE` with an existing notarytool Keychain profile. This command uploads the signed DMG to Apple. Only an accepted submission proceeds to ticket stapling, validation, Gatekeeper assessment and final checksum verification. A rejected submission leaves the previous DMG in place. Review the [Apple notarization guidance](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) and check the notary log for warnings.

Run [scripts/capture-rune.sh](../scripts/capture-rune.sh) to regenerate the nine README images with the debug build and sample data.

## Configure

After an installation change, use **Repositories → Open setup → Saved App**. Review the owner type and exact repository list, then verify again. For **Import App**, use the PEM picker. Keep keys and tokens out of TOML. See [permissions and rollback](organization-approval.md).

An absent or empty `repositories` list preserves the single-target warm pool. To migrate, pause and drain, then save repository setup again or merge these entries into existing sections. Keep existing App and installation IDs. The local allocator can run without a state variable. Slim routing requires publication.


```toml
[github]
scope = "repo"
target = "acme/web"
repositories = ["acme/web", "acme/api"]
weights = { "acme/web" = 2, "acme/api" = 1 }

[router]
enabled = false
```

Use Linux mode, one owner and the first selected repository as `target`. Weights range from 1 to 10 and default to 1. A sustained backlog with weights 2 and 1 aims for two registration opportunities per one. Runtime shares and job order are not guaranteed. Queue samples and fairness counters reset when the supervisor restarts.

One repository is sampled per cycle in rotation. Allow ten seconds by default plus API and processing time per cycle. A scan considers up to 100 queued and 100 in-progress runs, inspects up to eight runs and reads at most 300 jobs per run. Large queues can be delayed or missed. Jobs must request the local label and match all worker labels. Idle runners expire 120 seconds after registration.

`~/Library/Application Support/MiniRunner/work/usage.sqlite3` stores repository, worker ID and estimated duration rounded up to minutes. Ended jobs include failures. The displayed compute value does not account for free credits or actual bills. Worker recovery still uses `fleet.json`.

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

Budget for up to 12 GB of container memory with these settings. Reduce concurrency or memory if the Mac lacks headroom. On-demand pools ignore min_idle and max_idle. Shared caches live under `~/Library/Application Support/MiniRunner/cache`.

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

The [routing job](../.github/workflows/route.yml) runs entirely on `ubuntu-slim`. For shared organization runners, select **Use PAT**, enter the organization login alone and grant organization self-hosted runner management. To register individual organization repositories, enter `org/web, org/api`.

```toml
[router]
enabled = true
mac_enabled = true
github_enabled = true
blacksmith_enabled = false
blacksmith_budget_usd = 10
# github_max_concurrent = 1
# blacksmith_max_concurrent = 1
retry_seconds = 0
blacksmith_offline = false
publish_state = true
```

**Concurrency and queue readings**

- Update the app and the [shared workflow](../.github/workflows/route.yml) or [single-file example](../examples/router-workflow.yml) together. Older workflows ignore these limits and offline controls. Use a common policy and ledger across all callers for one owner.
- `github_max_concurrent` and `blacksmith_max_concurrent` each accept 0–256. Omit a value to use only the budget. Zero blocks new assignments. Subtract running and queued jobs plus reservations made in the last 120 seconds. A running job can overlap its reservation, which can delay dispatch. Monthly budget reservations are separate.
- Counts cover recognized hosted labels and `blacksmith-` labels on individually connected repositories. The `ubuntu-slim` routing check is excluded. Provider-wide idle capacity is unknown. Capped providers receive no new work in shared organization group mode, on a failed or incomplete scan, above eight active runs per repository or if the oldest scan is over 60 seconds old. Check the repository count and polling interval against this window.
- `retry_seconds` defaults to 0 and accepts up to 15. If the whole matrix cannot fit, the allocator can wait before reserving any slots. With Variables read access, slim rechecks roughly every three seconds for up to the configured wait, with a combined heartbeat and wait window of 33 seconds from startup. At timeout it allocates what fits and queues the remainder locally. Submitted jobs keep their `runs-on` value.
- Overview and CLI report recent queue counts. Overview can read recent reservations only in local SQLite mode. In shared mode inspect unexpired `holds` in `reservations.json`. The fields `count`, `github` and `external` represent Mac, GitHub and Blacksmith.

**Shared ledger setup**

1. Enable Hybrid and **Publish state** under **Runner priority**. Grant Variables write to the Mac and confirm it publishes `MINIRUNNER_STATE`. Use individually connected repositories and repository variables for private Free organization repositories.
2. Prepare one private `OWNER/minirunner-ledger` repository per owner. Initialize `reservations.json` once at the default branch root with the JSON below. The period rolls forward automatically in UTC. Settle outstanding reservations and migrate all callers together.
3. Set the caller Actions secret `MINIRUNNER_LEDGER_TOKEN` to a token with Contents read/write on the ledger repository alone. Give `MINIRUNNER_BILLING_TOKEN` the billing access below and Variables read where state is published (repository or organization). Restrict these secrets to trusted workflows.

```json
{"version":1,"month":"2000-01","github":0,"external":0,"holds":[]}
```

Slim holds local slots for 120 seconds and GitHub and Blacksmith reservations through the UTC month. Each reservation commits against the previous file SHA. Conflicts trigger a fresh read and calculation, up to four attempts total. Missing or corrupt files, failed writes and lost acknowledgments prevent external assignment. Canceled and short jobs keep their reservations. Subtracting both reported usage and reservations can stop dispatch early. Enabled [Blacksmith](https://www.blacksmith.sh/pricing) jobs reserve $0.124 for 31 minutes.

Enable [offline fallback](../examples/offline-fallback.yml) with `MINIRUNNER_OFFLINE_FALLBACK=true`. Zero slots trigger immediate overflow evaluation. For advertised free slots, slim polls for a post-start heartbeat for up to 24 seconds. The Mac targets ten-second updates while free. Check polling latency and API volume across repositories. Graceful shutdown, expiry or a missing heartbeat allow GitHub overflow by default. Capped providers are unavailable offline. For offline Blacksmith an organization repository must also enable Blacksmith and `blacksmith_offline` in the app, set `MINIRUNNER_OFFLINE_BLACKSMITH=true` and have a published policy no more than one hour old. State read or ledger errors queue builds on the Mac. Assigned jobs do not migrate. Disable fallback before stopping publication.

The [legacy local allocator](../examples/local-allocator.yml) uses the Mac SQLite ledger with publication off. Allocation waits when the Mac is busy or offline. Never mix ledger modes within an owner.

MiniRunner polls the owner's [monthly usage summary](https://docs.github.com/en/rest/billing/usage) every two minutes. Grant Plan read for individuals or Administration read for organizations. Failed reads, data over five minutes old, a new UTC month or insufficient headroom disable GitHub hosting.

If GitHub is enabled, missing, invalid or expired billing information blocks paid overflow as well. Only [organization repositories](https://docs.blacksmith.sh/introduction/quickstart) can use Blacksmith. A verified low balance can still select it when explicitly enabled.

Subtract gross Actions and cloud sandbox usage and 101 minutes at the [slim rate of $0.002](https://docs.github.com/en/billing/reference/actions-runner-pricing) from the [GitHub Free $12 monthly allowance](https://docs.github.com/en/billing/concepts/product-billing/github-actions). This covers the current check and 100 future checks. Divide the remainder by $0.186 (31 standard Linux minutes at $0.006) and round down for the build count. The slim timeout is one minute and the build timeout is 30 minutes. Routing and other workflows can consume the reserve. Shared billing, reporting delays and concurrent offline runs can invalidate estimates. Configure a GitHub Actions budget with stop usage enabled to block overages. Test locally with Python 3 and Node.js using `python3 scripts/test-router.py`.

## Runner operations

Complete onboarding before starting workers. Use trusted private repositories. Organization mode requires a private-only default runner group or a private-only group named `MiniRunner` with public repositories disabled. Pause and drain before changing targets, credentials, Docker contexts or labels.

Linux uses the official runner image pinned by digest. Keep that digest up to date. Install any build tools your workflow needs. Repository caches are separated by repository and OS. Organization workers use disposable caches. Native macOS requires an unpacked runner under `~/.local/share/minirunner/actions-runner`. Each worker gets a separate copy and HOME, but native jobs still run as the logged-in OS user. Use a dedicated account and machine for trusted workloads.

In on-demand mode free slots reflect remaining launch capacity. In warm mode they count idle runners. A routing variable is a snapshot and cannot reserve a slot across simultaneous workflow runs. The monthly compute amount covers reported net Actions and cloud sandbox usage when available.

### Opt-in tests

Use Colima on an ARM64 Mac, or set `MINIRUNNER_TEST_RUNTIME=docker` for Docker Desktop. The tests use isolated directories under your home directory because the macOS temporary directory may be outside the VM’s shared folders. Share work and cache directories with write access. Set `MINIRUNNER_TEST_JOBS=2` for two simultaneous runs. The first command checks mounts and job hooks without network access inside the container. The second command uses a real offline container and a synthetic registration to check recovery after abrupt supervisor process exit. For the third command, the live test, copy [the smoke workflow](../examples/smoke.yml) to `.github/workflows/smoke.yml` on the default branch of a dedicated private repository. The GitHub CLI account needs permissions to manage runners and dispatch workflows. With no runners online, the test queues a real job, simulates a supervisor restart during drain and verifies cleanup. It prints the temporary directory for diagnostics if interrupted.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
cargo test -p minirunner-core --lib docker_recovers_after_supervisor_exit -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
