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

Run [scripts/capture-rune.sh](../scripts/capture-rune.sh) to regenerate the English and Korean Rune screenshots with the debug build and sample data.

## Configure

On **This Mac**, choose one engine. MiniRunner recommends a reachable engine at first setup. Once saved, that choice stays in effect even when another engine is running.

| Engine | Installation and startup | Connection check |
| --- | --- | --- |
| Colima | With [Homebrew](https://brew.sh), choose **Install and start Colima**. For an existing installation, choose **Start Colima**. | `docker --context colima info` |
| [OrbStack](https://orbstack.dev/download) | Choose **Review Homebrew install** and select OrbStack, or download the app. Open OrbStack once and finish its setup. | `docker --context orbstack info` |
| Docker Desktop | Install the app and choose **Open Docker Desktop**. | `docker --context desktop-linux info` |

MiniRunner passes a context with each Docker command. [OrbStack may change the default Docker context on startup](https://docs.orbstack.dev/docker/). Check `docker context show` for other jobs running directly on the Mac.

In Terminal, run `minirunner install --runtime orbstack` to [install OrbStack with Homebrew](https://formulae.brew.sh/cask/orbstack) if needed and open it. Use `minirunner connect --runtime orbstack --fixed acme/web` for fixed runners or `minirunner connect --runtime orbstack --pool` for auto routing.

Before reinstalling, check the selected engine with `minirunner install --dry-run`. Running `minirunner install` uses the saved engine and defaults to Colima when there is no configuration. Installing another engine with `--runtime` leaves existing runners on their current engine.

**Tools and diagnostics → Review & install tools** shows optional packages and the commands to review before installing them in Terminal. Select **My CI uses Docker Compose** to require Compose on this Mac. Choose **Recheck** after installation. Compose and Buildx on the Mac do not install tools inside workers. If a public pull fails, check that the helper configured in Docker’s `credsStore` or `credHelpers` is on PATH. **Containers** shows running containers for the selected runtime.

The initial suggestion uses the smaller of available Mac RAM and the engine's reported VM memory when available. After reserving 1 GB it suggests one or two jobs with 1–6 GB each. Review or change the limits under **Review & start**. Leave capacity for other containers in the same VM.

## Fixed runners

Choose **GitHub → Fixed runners**, then select 1–8 runners on **Review & start**. The default is 2. The CLI equivalent for 4 is `minirunner connect --fixed acme/private-web --count 4`. Sign in with [GitHub CLI](https://cli.github.com/manual/gh_auth_login) as a repository administrator. The CLI uses the system credential store where possible and may fall back to a file.

- **Resize** by pausing and waiting for all runners to exit, then choose **Runner mode → Change runner count**. Save and click **Resume**. The same CLI command works for the connected repository after it drains. Omitting `--count` keeps the saved count. Neither path changes your workflow.
- The selected count sets the maximum number of simultaneous jobs. Fixed runners start scaling down at half the CPU pause threshold (40% CPU by default). Low memory or disk space can also reduce concurrency. When you lower the count, extra registrations stay offline. Increasing the count reuses valid identities for the same repository and Docker engine before registering any additional runners.
- Each registration uses a [one-hour token](https://docs.github.com/en/rest/actions/self-hosted-runners#create-a-registration-token-for-a-repository) piped to a temporary container. Separate job containers use read-only identity volumes named `minirunner-mr-fixed-<id>-identity` in the selected Docker engine. Treat the volumes as credentials.
- MiniRunner records only the registration identifiers in the configuration and in `~/Library/Application Support/MiniRunner/work/fixed/`, where partial setup can be resumed. Job files can survive between jobs. Pause drains running jobs and removes their containers and scratch directories. Registration volumes and project caches survive. [Use trusted workflows only.](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners)
- While running, MiniRunner checks private access and all enabled registrations through GitHub CLI about once a minute. If verification fails, it drains the listeners and checks again. Keep GitHub CLI signed in. Stop and unregister runners before changing repository visibility.
- A dispatch can race with shutdown. If GitHub assigns a new job just as the listener is draining, its start hook blocks the job before any workflow steps run. Check the Actions log and rerun the job once the runner is ready.
- To switch modes, pause and wait for all workers to exit. Use **Runner mode → Edit connection** from fixed mode or **Repositories → Mode & repositories** from automatic mode. Review the new workflow label and resume. Old registrations and App grants are retained. Only one mode runs at a time.
- To disconnect permanently, match the names in **Runner mode → View on GitHub**. For offline registrations retained after a reduction, check the same repository and runtime in the `work/fixed/` journal. Runner names are `mr-fixed-` followed by the saved key. Confirm which registrations belong to this Mac, stop them and [remove their GitHub registrations](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners). Remove just the corresponding identity volumes in the selected engine. If a volume was lost, remove that offline registration and repeat setup for the same repository and runtime. Other valid slots are reused.

### Share fixed runners

Choose either example. Both use [`runs-on: self-hosted`](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/use-in-a-workflow) without a preliminary job. A job waits if there are no eligible runners online.

```sh
# Two registrations per repository, six total, two concurrent on this Mac
minirunner connect --fixed acme/web,acme/api,acme/mobile --count 2

# Two registrations shared by the selected repositories in an existing group
minirunner connect --fixed-org acme --group MiniRunner --count 2
```

- **By repository** requires administrator access to each private repository and read access to Actions. MiniRunner polls queued and in-progress workflows one repository at a time. It counts eligible queued self-hosted jobs matching Linux and the container architecture. Scans slow down with API demand. Results older than 60 seconds cannot trigger a move. Only idle capacity can move. Starting listeners and jobs uploading results keep their slots. Each repository keeps its own registrations and identity volumes.
- **Organization group** uses GitHub assignment. Create or select a group under **Organization settings → Actions → Runner groups**. Select **Selected repositories** and disable public access. Add only trusted private repositories. The group must belong to this organization. Check any workflow restrictions. If needed, grant GitHub CLI organization access with `gh auth refresh -h github.com -s admin:org`. [GitHub group access](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/manage-access)
- **Review changes** after pausing and waiting for runners to exit. Use **Runner mode → Edit connection**. For groups, edit access on GitHub first. MiniRunner verifies the selected set before and after registration, then about once per minute. It checks the repository name and ID at job start, too. A change to repository identity or group membership stops new work until resolved. Jobs from different repositories can share files and caches on a group runner. Keep different trust levels isolated. [GitHub security guidance](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners)
- **Recovery** uses `<repository-id>-<runtime>.json` or `org-<org-id>-<group-id>-<runtime>.json` in `work/fixed/`. GitHub can [remove stale offline registrations](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners). Reopen setup to register missing listeners.

![Select a restricted organization runner group](screenshots/fixed-org.png)

### Check Docker on a Mac mini

**For a temporary disconnect, wait for the next check.** While running, the supervisor periodically probes the saved engine. It holds new Linux registrations and retains existing worker records until Docker responds. It then checks containers again and starts any required workers. A manual pause stays in place. Retry failed GitHub jobs separately.

1. If the engine is stopped, use the dashboard to start or open it. Terminal equivalents are `colima start --activate=false` and [`orb start`](https://docs.orbstack.dev/headless).
2. If Docker stays unavailable, run `docker context ls` and the matching connection check in the table above as the runner user. Colima can report `already running` after its VM has stopped.
3. Restart only after other jobs finish. A restart interrupts every container on the selected engine. Choose **Copy restart command** and run it in Terminal. For Colima, use `colima stop && colima start --activate=false && docker --context colima info`. For OrbStack, use `orb restart docker && docker --context orbstack info`. MiniRunner never runs these commands automatically. Keep your profile and volumes.
4. If Docker is healthy but jobs still wait, check `minirunner status` for a pause or free disk space below `disk_hard_floor_gb` (12 GB by default).

**Native Mac runners** are managed separately. MiniRunner Linux containers do not mount the host Docker socket. For jobs invoking Docker or Compose directly, select a Docker-capable runner using its actual labels. For example, `runs-on: [self-hosted, macOS, ARM64]` selects an Apple silicon Mac with those default labels. After verifying OrbStack on the Mac, set `DOCKER_CONTEXT: orbstack` in the job environment to target it. Changing the MiniRunner engine does not move an independently registered runner.

## Auto routing setup

Auto routing uses a private GitHub App owned by the user or organization by default. [Switching an existing connection](organization-approval.md#switching-an-existing-connection) covers device sign-in, standby and old GitHub grants. Runtime tokens for a reviewed private App request only the approved repository names and routing permissions. If removing repositories on GitHub causes token issuance to fail, review the new selection and save it again.

To change access, pause and wait for workers to finish. Go to **Repositories → Mode & repositories**, confirm the runtime, select **Manage repositories** and adjust the GitHub installation. Click **Check access** and review the full selection before saving. For older configurations, use **Saved App**, confirm the owner type and enter the exact list. **Import App** uses a local PEM picker. Keep keys and tokens out of TOML. See [permissions and rollback](organization-approval.md).

An absent or empty `repositories` list preserves the single-target warm pool. To migrate, pause and drain, then save repository setup again or merge these entries into existing sections. Keep existing App and installation IDs. The local allocator can run without a state variable. Slim routing requires publication.


```toml
[github]
scope = "repo"
target = "acme/web"
repositories = ["acme/web", "acme/api"]
weights = { "acme/web" = 2, "acme/api" = 1 }

[router]
enabled = false
github_auto = false
```

Use Linux mode, one owner and the first selected repository as `target`. Weights range from 1 to 10 and default to 1. A sustained backlog with weights 2 and 1 aims for two registration opportunities per one. Runtime shares and job order are not guaranteed. Queue samples and fairness counters reset when the supervisor restarts.

One repository is sampled per cycle in rotation. Allow ten seconds by default plus API and processing time per cycle. A scan considers up to 100 queued and 100 in-progress runs, inspects up to eight runs and reads at most 300 jobs per run. Large queues can be delayed or missed. Jobs must request the local label and match all worker labels. Idle runners expire 120 seconds after registration.

`~/Library/Application Support/MiniRunner/work/usage.sqlite3` stores repository, worker ID and estimated duration rounded up to minutes. Ended jobs include failures. The displayed compute value does not account for free credits or actual bills. Worker recovery still uses `fleet.json`.

For **fixed runners**, pause and wait for all listeners to exit. Select **Runner mode → Change engine** and review the repository or group again. Each engine has separate registrations and Docker volumes. The previous registrations stay offline. Avoid editing the runtime in TOML directly or copying credentials between engines.

For **auto routing**, pause and drain, then use **Repositories → Mode & repositories**. To configure manually, quit the dashboard, stop the supervisor and edit the existing section in `~/.config/minirunner/config.toml`. Start the selected engine before restarting MiniRunner.

```toml
[runners]
linux_runtime = "colima" # colima | orbstack | docker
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

### When do runners start after a reboot?

User LaunchAgents and login items start **when you log in**. [FileVault prevents automatic login.](https://support.apple.com/en-us/102316) Locking the screen after login keeps the session running.

- **Separately registered macOS runner** — Run `./svc.sh status` in the runner directory to check its login service.
- **Standalone Linux runner container** — Check that `orbctl config get app.start_at_login` returns `true` so OrbStack starts at login. With the [`unless-stopped` restart policy](https://docs.docker.com/engine/containers/start-containers-automatically/), a container you stopped manually stays stopped.
- **Standalone cleanup** — Run `minirunner cleanup --background on` once. Check the policy with `minirunner cleanup --dry-run` and the process with `launchctl print "gui/$(id -u)/com.minirunner.cleanup"`. If you only use separate runners and standalone cleanup, you can leave the menu bar app out of login items.

## Automatic disk cleanup

Open **Cache → Settings** to adjust the target and add a project path, macOS runner installation or CI cache name. Xcode indexes and intermediate files have their own switch. Choose **Save**. Removing a folder from the list keeps its files. Use **Cache → Turn off** to stop automatic eviction.

![Example cache screen showing free space, policy and enrolled folders](screenshots/cache.png)

1. The supervisor normally checks MiniRunner's cache every minute. Defaults are 30 GiB and 14 days. Active worker caches stay protected.
2. When free space drops below the target, the supervisor clears eligible MiniRunner caches first. New installs target 30 GiB (about 32.2 GB). Existing targets are preserved. Only if space is still low does cleanup consider enrolled folders, oldest first. Each eligible unit must be untouched for at least 24 hours. MiniRunner checks actual free space after each removal.
3. Cleanup checks for running jobs and builds, open files, active markers (`.minirunner-active`) and symbolic links. If no safe candidates remain it stops. The default 12 GiB floor for new jobs remains in effect even with automatic cleanup off.

| Example enrollment | Eligible generated files |
|---|---|
| Rust project `~/dev/app` | Cargo's `target/debug/build` and `target/debug/incremental` |
| Flutter project `~/dev/mobile` | `build/test_cache`, `build/app/intermediates` and `.dart_tool/flutter_build` |
| Next.js app `~/dev/site` | Generated `.next` with a Next.js manifest or generated route types. Register each app with a direct `next` dependency separately in a monorepo. |
| Xcode switch | Module caches, indexes and `Build/Intermediates.noindex` in DerivedData. Archives, simulators and Swift package checkouts stay in place. |
| Native macOS runner `~/actions-runner` | Generated `.next` and pnpm-installed `node_modules` in default `_work/repo/repo` checkouts after seven days without checkout activity or changes to those files |
| CI cache name `web-ci` | `next/pr-N/64-hex-key` and `pnpm-store/vN` under `~/Library/Caches/web-ci` |

Additional folders are opt-in. Enroll the installation directory containing `.runner`. MiniRunner preserves the checkout, `_tool`, local development dependencies, container images and volumes. Within Git checkouts, `.next`, `.dart_tool/flutter_build` and runner dependencies must be ignored and contain no tracked files. Cleanup never follows dependency links. Keep only reproducible files in these build folders. The first build after cleanup may need to fetch dependencies again.

On a Mac using a separate native GitHub runner, optionally start local cleanup at login. This mode needs no GitHub connection, Keychain or Docker access. It yields to the supervisor while the supervisor is running.

```sh
export PATH="/Applications/MiniRunner.app/Contents/MacOS:$PATH"
minirunner cleanup --add-project ~/dev/app  # use your actual project path
minirunner cleanup --add-ci web-ci          # use your actual CI cache name
minirunner cleanup --add-runner ~/actions-runner
minirunner cleanup --xcode on
minirunner cleanup --threshold 50          # target 50 GiB free
minirunner cleanup                        # preview eligible local entries
minirunner cleanup --background on          # start the cleanup worker at login
```

`minirunner cleanup --apply` checks enrolled folders once with the same safeguards. Use `--remove-runner ~/actions-runner` or `--xcode off` to exclude a source. `--disable` and `--enable` cover both the managed cache and enrolled folders. Use `minirunner cleanup --background off` before removing the app to uninstall the cleanup login item. `minirunner stop` stops the runner supervisor only.

## Free runner pool

To reuse an installed App, follow the [team App instructions](organization-approval.md#pre-registered-team-app). Offline standby is optional. After setup, `minirunner standby config` prints the non-secret Worker configuration. [Deploy the Worker](../cloudflare/standby/README.md) separately and run `minirunner standby on`. The supervisor publishes `MINIRUNNER_MAC` about every 30 seconds. The Worker checks once a minute and considers hosting after an explicit shutdown or more than 90 seconds of silence. Pause disarms the signal. Before disconnecting, disable the cron trigger, run `minirunner standby off` and check that the published signal is paused.

1. Select **Organization → Free pool** in setup or run `minirunner connect --org acme --pool` for a new organization connection. Approve repository Variables read/write and organization Administration read in addition to the base grants. For a saved App, pause, drain, use **Runner priority → Set up free pool → Open GitHub Apps**, approve the grants for the installation and check access again. Personal pools use local `self-hosted` jobs only. [Approval guide](organization-approval.md#free-runner-pool-review)
2. Enable only the services whose organization-wide policies you can change. In [GitHub budgets](https://docs.github.com/en/billing/how-tos/set-up-budgets) choose an Actions product budget for the whole organization, $0 and **Stop usage when budget limit is reached**. For Blacksmith [install the App](https://docs.blacksmith.sh/introduction/quickstart) for every selected repository and set [GitHub Actions spend limits](https://docs.blacksmith.sh/blacksmith-administration/spend-limits) to $0 with **Block new work**. Install the [CLI](https://docs.blacksmith.sh/blacksmith-cli/overview) in `~/.local/bin`, `/usr/local/bin` or `/opt/homebrew/bin` and run `blacksmith auth login` as the Mac user running MiniRunner. MiniRunner reads limits and never changes them. A service without a verifiable limit is skipped.
3. Check **Runner priority** or `minirunner status` for the last confirmed destination. Preview the [single-job workflow](../examples/free-pool.yml) with `minirunner init --pool --print`. Set `runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}` on compatible Linux jobs and remove any unused Auto job, matrix references and routing dependencies. Check for conflicting organization variables, other eligible self-hosted runners and support for ARM64 and x64. Use one publisher per repository.

**Admission** starts with two Mac slots when both host and VM can fit at least 3 GB per worker after reserving 1 GB. Smaller machines start with one. Resource pressure and existing workers reduce available capacity. When full, the Mac tries GitHub, then Blacksmith, then the self-hosted queue. A queued or running job observed on a provider temporarily excludes that provider. The Mac samples repositories in turn. If any queue is incomplete or older than 60 seconds, the pool stays local. This can happen with many repositories or slow API calls. Multiple simultaneous runs can read the same value. Jobs keep the label they already selected.

**Spending checks** run independently about once a minute. Errors, samples over 120 seconds old and UTC month changes disqualify the affected provider. GitHub requires an [enforced budget](https://docs.github.com/en/rest/billing/budgets#get-all-budgets-for-an-organization) and zero net [owner usage](https://docs.github.com/en/rest/billing/usage) for Actions and cloud sandboxes. The pool conservatively subtracts gross use from the [Free allowance of $12](https://docs.github.com/en/billing/reference/product-usage-included), even on larger plans, leaving room for 361 [Linux minutes at $0.006](https://docs.github.com/en/billing/reference/actions-runner-pricing). Blacksmith must report a matching organization, no runner spend and unblocked usage via `blacksmith usage limits --group runners --format json --org acme`. Providers may block jobs based on newer usage or overlapping budgets. These checks cannot guarantee the total invoice or cover unrelated charges.

**Disconnect** by pausing and waiting for jobs to finish. Check **Settings → Secrets and variables → Actions → Variables** on every target. Confirm `MINIRUNNER` is `self-hosted` before removing access. Move callers to the local label, switch modes and remove unused variables and permissions. A clean supervisor stop or configuration change attempts to restore the local label. Quitting the dashboard alone leaves the supervisor running. A crash, sleep or failed write can leave the previous value indefinitely. Restore `self-hosted` manually if needed.

## GitHub Auto

Use Auto for independent Linux jobs that can run on either this Mac (normally ARM64) or a GitHub-hosted x64 runner. Check that the build tools and any downloaded binaries support both architectures. A dedicated GitHub App or PAT needs repository Variables read/write on each selected private repository. This mode uses a Linux repository pool with `github_auto = true` and `enabled = false` in `[router]`. It uses no public endpoint, Cloudflare account, shared ledger or billing token.

1. On first setup choose **GitHub Auto**, or run `minirunner connect --auto` in an interactive terminal. For an organization add `--org acme`. Confirm the owner, permissions and selected repositories before saving. The CLI runs the supervisor in the foreground. Later, `minirunner connect` reuses your settings.
2. To change a saved connection, pause and drain, then choose **Runner priority → Set up GitHub Auto**. Click **Open GitHub Apps**, grant **Variables → Read and write** in App settings and approve the new grant for the installation. Verify access in MiniRunner, save, then resume. Look for a successful capacity update in Overview or `minirunner status`.
3. In **Workflow → First run**, copy the file and open the editor. Paste the YAML if needed. Review and commit `.github/workflows/minirunner.yml` in a trusted private repo. The check runs on changes to that file, or manually with **Actions → MiniRunner check → Run workflow** after merging to the default branch. Auto accepts 1–256 test jobs. The check prints the runner identity without checking out your code.
4. For existing CI, save [choose-runner.yml](../.github/workflows/choose-runner.yml) under `.github/workflows/` in the caller repository. Use the app or CLI copy for a custom label. Follow the [single job](../examples/github-auto.yml) or [matrix](../examples/github-auto-matrix.yml) example. Include `route` in the job’s existing dependencies. For a matrix, pass `job_count` once, read `fromJSON(needs.route.outputs.matrix)`, use `matrix.runner` for `runs-on` and split the tests by the zero-based `matrix.shard`. Keep deployments outside the matrix.

In a second terminal, run `minirunner init [--local | --pool | --auto | --router] [--print] [directory]` inside a checkout or point it at a checkout. The default check follows the saved policy. The flags select a file without changing the Mac. Use `--print` to preview, or `--router` to create just the reusable workflow. The command refuses symlinks in the workflow path, preserves existing files and never commits or pushes.

**How a run is assigned**

- MiniRunner checks that each repository is still private, then writes `MINIRUNNER_CAPACITY` to its Actions variables. The JSON contains only `version` (1), `mac_label`, `updated_at` (Unix seconds), `free_slots` and `offline`. Changes go out on a supervisor cycle. Unchanged capacity targets a 30-second refresh. Polling, processing and API latency can extend that interval.
- One `ubuntu-slim` job reads the variable available to this workflow run. For five shards and two free slots, two run locally and three on `ubuntu-latest`. With no free slots, an offline flag or a sample older than 90 seconds, all shards use GitHub. Concurrent runs may see the same slots. The Mac enforces its own limit and excess local jobs wait. [Assigned jobs keep their labels](https://docs.github.com/en/actions/reference/runners/self-hosted-runners).
- An absent or malformed variable or a mismatched label stops the check. Confirm publication in Overview, check **Settings → Secrets and variables → Actions → Variables** in the repository, confirm the grant, update the workflow’s label if needed, then start a new run.
- Both the check and hosted builds can [incur charges](https://docs.github.com/en/billing/concepts/product-billing/github-actions), including while the Mac is paused. Auto has no spending limit. Set a GitHub Actions budget or use **This Mac only**.

**Turn off Auto** by changing callers to the local label first. Remove the Auto matrix dependency, the unused `route` job and any Auto check, or replace the check with `minirunner init --local --print` output. Wait for old runs to finish. Switch MiniRunner to **This Mac only**, remove the App's Variables grant if no longer required and verify the saved selection. Clear the unused repository variable. Stopping updates alone lets existing Auto workflows send jobs to GitHub after expiry.

## Routing

For shared reservations, usage checks and optional Blacksmith, open **Runner priority → Advanced** and review the [Hybrid caller](../examples/hybrid.yml). Turn off GitHub Auto before enabling this mode.

The [basic example](../examples/ci-workflow.yml) waits for local runners. Every 10 seconds by default, MiniRunner reserves 1 GB of available RAM and divides the remainder by the per-worker budget. CPU capacity drops in steps as utilization approaches 80%. Three consecutive high samples pause admissions and three healthy samples resume them. Running jobs can temporarily exceed the new limit.

The [routing job](../.github/workflows/route.yml) runs entirely on `ubuntu-slim`. For shared organization runners, select **PAT**, enter the organization login alone and grant organization self-hosted runner management. To register individual organization repositories, enter `org/web, org/api`.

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

1. Enable Hybrid and **Publish state for slim routing** under **Runner priority → Advanced**. Grant Variables write to the Mac and confirm it publishes `MINIRUNNER_STATE`. Use individually connected repositories and repository variables for private Free organization repositories.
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

Complete onboarding before starting workers. Use trusted private repositories. Pause and drain before changing targets, credentials, Docker contexts or labels.

For disposable runners, organization mode prefers a default or `MiniRunner` [runner group](https://docs.github.com/en/rest/actions/self-hosted-runner-groups) with `visibility: private` and public repositories explicitly disabled. GitHub Free can report the organization's own default group as `all` even when it excludes public repositories. MiniRunner accepts this case only when GitHub confirms the matching organization and its Free plan, the group is not inherited and `allows_public_repositories` is false.

A runner-only token may omit the [organization plan](https://docs.github.com/en/rest/orgs/orgs#get-an-organization). If your existing GitHub CLI login can read the plan, set `verify_free_plan_with_gh = true` under `[github]`. This option defaults to false. When the API omits the plan, MiniRunner can ask `gh` for the organization ID, login and plan using the CLI's own account. It checks both identity fields and requires the Free plan. Unavailable or inconsistent information prevents registration. In this disposable runner mode the CLI only checks the plan. Fixed runners use the CLI for registration and access checks.

In a shared group, `runs-on: self-hosted` lets GitHub assign a job to any eligible runner, including existing machines. Keep these jobs portable across the available operating systems. MiniRunner counts its own workers when enforcing `max_concurrent`. In warm mode it replaces occupied capacity until it reaches the cap, then returns to the configured idle count as jobs finish.

Linux uses the official runner image pinned by digest. Keep that digest up to date. Install any build tools your workflow needs. Repository caches are separated by repository and OS. Disposable organization runners use per-job caches. Fixed organization runners may reuse caches across repositories. Native macOS requires an unpacked runner under `~/.local/share/minirunner/actions-runner`. Each worker gets a separate copy and HOME, but native jobs still run as the logged-in OS user. Use a dedicated account and machine for trusted workloads.

In on-demand mode free slots reflect remaining launch capacity. In warm mode they count idle runners. A routing variable is a snapshot and cannot reserve a slot across simultaneous workflow runs. The monthly compute amount covers reported net Actions and cloud sandbox usage when available.

### Opt-in tests

On an ARM64 Mac, Colima is the default. Set `MINIRUNNER_TEST_RUNTIME=orbstack` for OrbStack or `MINIRUNNER_TEST_RUNTIME=docker` for Docker Desktop. The tests use isolated directories under your home directory because the macOS temporary directory may be outside the VM’s shared folders. Share work and cache directories with write access. Set `MINIRUNNER_TEST_JOBS=2` for two simultaneous runs. The first command checks mounts and job hooks without network access inside the container. The second command uses a real offline container and a synthetic registration to check recovery after abrupt supervisor process exit. The third command tests three persistent listeners, consecutive jobs, pause, recovery and resizing from three to one and back on a network-isolated engine with synthetic identities. The fourth command uses simulated GitHub responses and isolated containers to check group reuse, repository handoff and revocation. For the final command, the live test, copy [the smoke workflow](../examples/smoke.yml) to `.github/workflows/smoke.yml` on the default branch of a dedicated private repository. The GitHub CLI account needs permissions to manage runners and dispatch workflows. With no runners online, the test queues a real job, simulates a supervisor restart during drain and verifies cleanup. It prints the temporary directory for diagnostics if interrupted.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
cargo test -p minirunner-core --lib docker_recovers_after_supervisor_exit -- --ignored
cargo test -p minirunner-core --lib docker_fixed_runners -- --ignored
cargo test -p minirunner-core --lib docker_shared_group -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
