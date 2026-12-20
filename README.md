<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Run private GitHub Actions jobs on your Apple silicon Mac.</strong><br>
A native Rune dashboard, a Rust supervisor and Linux runners on Colima.</p>
<p align="center"><a href="README.ko.md">한국어</a> · <a href="#quick-start">Quick start</a> · <a href="examples/ci-workflow.yml">Workflow</a> · <a href="docs/operations.md">Operations</a></p>

![Rune dashboard with two repositories sharing a two-worker budget](docs/screenshots/overview.png)

**Share one Mac across private repositories.** One of two slots is busy here. A queued job in another repository can start an ephemeral runner in the remaining slot. Local mode needs no Actions variables or external server.

*All nine Rune screenshots use sample data.*

## Quick start

Install Rust and the Xcode command line tools on an Apple silicon Mac. From the repository root, run the following command to open the menu bar app.

```sh
cargo run --locked --release
```

For a drag-and-drop installer, run [the packaging script](scripts/package-macos.sh) or download the `MiniRunner-dmg` artifact from a successful [Release workflow](.github/workflows/release-macos.yml). See [build and signing](docs/operations.md#build).

### 1 · Choose the runtime

Choose **Colima** or **Docker Desktop**. Colima needs the Docker CLI. With Homebrew, run `brew install colima docker` and `colima start --activate=false`. For Docker Desktop, open the app and wait for its engine. Select **Recheck**. **Next** verifies the selected engine again without switching your default context.

**Containers** lists running containers for the saved runtime. Select **Refresh** to update it. Compose and Buildx are optional unless a job uses them. A Docker credential helper stores registry logins separately from GitHub runner authentication. A missing configured helper can break even public pulls. Restore it on PATH or review Docker’s `credsStore` and `credHelpers` settings.

Select **My CI uses Docker Compose** to require `docker compose version` on this Mac. Under **Review & install tools**, check the missing packages you want. Review the Homebrew sources and commands before choosing **Install selected in Terminal**. Wait for Terminal to finish, then select **Recheck**. If Homebrew is missing, follow [brew.sh](https://brew.sh) first. Setup does not change workflows or install tools inside worker containers.

![Setup with Colima selected and Docker Desktop available](docs/screenshots/setup.png)

### 2 · Select repositories and a shared limit

1. Choose **New App**, **Import App** or **Saved App**. Select **Organization** or **Personal** and enter private repositories under one owner, such as `acme/web, acme/api`.
2. **Review scope and permissions**. For a new App select only those repositories on GitHub. For import enter both numeric IDs and choose a local RSA PEM after review. Select **Verify with GitHub** to check the exact grants.
3. Review slots and memory, then **Save new Keychain entry and enable runners** only when ready. See [permissions and rollback](docs/organization-approval.md).

| Select repositories | Set the Mac-wide limit |
| --- | --- |
| ![Private repository selection](docs/screenshots/github.png) | ![Two slots at six GB each](docs/screenshots/limits.png) |

Alternatively choose **Use PAT**, enter `owner/web, owner/api` and grant **Administration** read/write and **Actions** read. Priority routing does not require Variables access. Credentials live in macOS Keychain. [Migration and priority settings](docs/operations.md#configure)

### 3 · Add one line to your job

Choose **Workflow → Copy runs-on** and replace the job's existing `runs-on` line. For a new workflow, save the [basic example](examples/ci-workflow.yml) as `.github/workflows/ci.yml` in your private repository.

```yaml
runs-on: minirunner-linux
```

GitHub selects an online, idle runner with this label. Jobs queue if the Mac is offline or all runners are busy. When switching from Router, remove `route` from the job's `needs` list and delete the `route` job once nothing depends on it.

![Workflow with Copy runs-on and the optional Router](docs/screenshots/router.png)

**What if four jobs arrive together?** MiniRunner checks one repository per cycle in rotation, every ten seconds by default. With a limit of two, up to two jobs run while the others wait on GitHub. When a slot opens, repository weights and previous allocations guide the next registration. Use `needs` for execution order.

**Repositories** shows sampled queues, active and ended jobs, and the estimated value of local execution at the standard hosted Linux rate. This estimate excludes free credits and actual charges.

![Per-repository jobs and estimated compute value](docs/screenshots/repositories.png)

**Current limit / max** shows the live concurrency limit and your configured ceiling. As CPU load rises or available memory drops, MiniRunner reduces new admissions and lets running jobs finish.

### Optional · Mac → GitHub → Blacksmith

Turn on **Hybrid routing** and **Publish state** under **Runner priority** and choose **Save priority**. One Mac applies this order to its connected private repositories or a private organization runner group. Connect one owner at a time. Jobs using only `runs-on: minirunner-linux` stay local.

![Mac priority, estimated GitHub credit and Blacksmith budget](docs/screenshots/priority.png)

**Replace the old routing YAML.** Each run starts with one `ubuntu-slim` check. MiniRunner sets aside 100 one-minute checks ($0.20) plus the current check. GitHub builds require another $0.186 each for 31 Linux minutes. When GitHub is disabled, out of credit or at its configured limit, eligible organization repositories can use explicitly enabled Blacksmith. If the credit check fails, excess builds wait locally.

**Limits and wait time** are optional. Leave a provider limit blank for budget-only routing or set it to zero to block new assignments. With a limit, MiniRunner subtracts running and queued jobs across the connected repositories and reservations from the last 120 seconds. Set a wait of 1–15 seconds to recheck capacity before assigning a full matrix. The default is zero. See [coverage and offline behavior](docs/operations.md#routing).

**Complete the [shared ledger setup](docs/operations.md#routing) first.** Each reservation writes a commit to the owner's private `minirunner-ledger` repository. Configure a ledger-only write token and a usage/state read token in each caller. Unverified state or reservations queue builds on the Mac.

1. Copy the [shared workflow](.github/workflows/route.yml) to `.github/workflows/route.yml` in your private repository. Save the [caller](examples/hybrid.yml) as `.github/workflows/ci.yml` or merge its jobs into your workflow. Keep existing steps and dependencies.
2. To share one copy, publish the shared file in an accessible repository and pin its commit with `uses: OWNER/REPO/.github/workflows/route.yml@COMMIT_SHA`. For a single job use the following pattern.


```yaml
jobs:
  route:
    uses: ./.github/workflows/route.yml
    secrets:
      MINIRUNNER_LEDGER_TOKEN: ${{ secrets.MINIRUNNER_LEDGER_TOKEN }}
      MINIRUNNER_BILLING_TOKEN: ${{ secrets.MINIRUNNER_BILLING_TOKEN }}
  build:
    needs: route
    runs-on: ${{ needs.route.outputs.runner }}
    timeout-minutes: 30
    steps:
      - uses: actions/checkout@v4
      - run: echo "Running on $RUNNER_NAME"
```

For six independent shards, set `job_count: 6` in the caller and partition tests by `matrix.shard`. With two local slots and estimated GitHub credit for three, Blacksmith can take the sixth shard. If disabled, that shard queues locally. Avoid duplicating deployments.

- GitHub hosting is skipped if usage cannot be verified. Use a PAT with **Plan read** for personal billing or credentials with **Administration read** for organizations.
- Install Blacksmith separately. It defaults to off with a $10 initial monthly reservation limit when enabled. Check spending controls at each provider.
- The [single-file example](examples/router-workflow.yml) uses the same ledger. Enable [offline fallback](examples/offline-fallback.yml) with the Actions variable `MINIRUNNER_OFFLINE_FALLBACK=true`. Slim then waits up to 24 seconds to confirm advertised free slots. Jobs already assigned to a Mac cannot migrate automatically.
- Offline Blacksmith routing defaults to off. Organization repositories must additionally enable it in the app and set `MINIRUNNER_OFFLINE_BLACKSMITH=true`. Capped providers are unavailable offline.

**Overview** distinguishes running jobs, idle workers, available launch slots and reservations. A dash marks unavailable readings, including reservations held only in the shared ledger. The separate [MacBook and iPhone status check](status/README.md#temporary-browser-check) is off by default.

## Watch a job finish

Push to `main` and compare `RUNNER_NAME` in the example build log with **Workers**. Here `w1` is running `next-build`. Choose **Pause** to stop offering new slots while active jobs finish. **Resume** resumes queue scans.

![Workers showing the active build](docs/screenshots/workers.png)

Each ephemeral runner handles one job. After it exits, MiniRunner removes its workspace. **Cache** shows reusable entries and locks. Cleanup skips paths that a worker is using.

![Cache sizes and active locks](docs/screenshots/cache.png)

Closing the dashboard leaves the supervisor running. Use `minirunner stop` to drain and shut it down. [CLI, runtime settings and tests →](docs/operations.md) · [MIT](LICENSE)
