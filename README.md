<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Run GitHub Actions for your private repositories on one Apple silicon Mac.</strong></p>
<p align="center"><a href="README.ko.md">한국어</a> · <a href="docs/getting-started.ko.md">한국어 입문 가이드</a> · <a href="#quick-start">Quick start</a> · <a href="#free-runner-pool">Free runner pool</a> · <a href="#github-auto">GitHub Auto</a> · <a href="docs/operations.md">Operations</a></p>

![The Rune dashboard shows an active build, one free slot and the Mac’s resource history](docs/screenshots/overview.png)

Choose **Fixed runners** to run trusted private repositories on this Mac. Select **1–8 runners**, with **2** as the default. Choose **Auto routing** for disposable runners or hosted capacity. Updating the app preserves your existing connection.

| Mode | Setup | When no matching runner is idle |
| --- | --- | --- |
| **Fixed runners** | GitHub CLI registers reusable Linux runners per repository or in an organization runner group | Jobs queue, including when the Mac is off |
| **Auto routing** | A GitHub App manages on-demand runners for selected repositories | Your policy queues jobs or routes new jobs to eligible hosted runners |

## Quick start

Download the `MiniRunner-dmg` artifact from a successful [Release workflow](.github/workflows/release-macos.yml) run and drag MiniRunner to Applications. To build from source, install Rust and Xcode Command Line Tools, then run `cargo run --locked --release` at the repository root. [Build and signing](docs/operations.md#build) · [Korean quick guide](output/pdf/MiniRunner-Modes.ko.pdf)

On **This Mac**, choose a ready engine from Colima, [OrbStack](https://orbstack.dev/download) and Docker Desktop, then select **Continue to GitHub**. Open OrbStack once after installation. To set up fixed runners in Terminal, use `minirunner connect --runtime orbstack --fixed acme/web`. [Switch engines and troubleshoot Docker](docs/operations.md#check-docker-on-a-mac-mini)

![Choose fixed runners or automatic routing](docs/screenshots/github-fixed.png)

### Fixed runners

1. Install [GitHub CLI](https://cli.github.com/) and run `gh auth login` as a repository administrator.
2. Choose **Fixed runners → By repository**. Enter `owner/repo`, paste a GitHub URL or enter a comma-separated list such as `acme/web, acme/api`. For an existing shared group, select **Organization group** and enter its organization and group name.
3. On **Review & start**, select the number of **Fixed runners** and check the memory limit per runner. For example, choose 4 and click **Start 4 runners**. Look for the `mr-fixed-` entries in **Settings → Actions → Runners** on GitHub.

![Four fixed runners with a 2 GB per-runner memory limit](docs/screenshots/fixed-review.png)

To change the count, click **Pause** and wait until all runners exit. Select **Runner mode → Change runner count**, choose a number, save and click **Resume**. Surplus registrations stay offline for reuse. The workflow stays the same.

```yaml
runs-on: self-hosted
```

GitHub assigns work to any idle matching runner, including other self-hosted runners available to that repository. There is no automatic hosted fallback.

**Use only trusted workflows.** Files can persist between jobs. Each runner keeps its credentials in a separate Docker volume. MiniRunner saves no App key or PAT for this mode. GitHub CLI may use your Keychain. Stay signed in for periodic privacy checks. [Security guidance](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners) · [Switching modes and removal](docs/operations.md#fixed-runners)

### Sharing fixed runners

With three trusted private repositories and a limit of two, the Mac can run two jobs at once.

| Choice | GitHub registrations | Assignment |
| --- | --- | --- |
| **By repository** | Two per repository, six in total | MiniRunner checks the queues and switches only idle capacity. Unused registrations show as offline. |
| **Organization group** | Two for the organization | GitHub sends work from the approved repositories to the same two runners. |

For a group, first choose **Selected repositories** and turn off public access in **Settings → Actions → Runner groups** on GitHub. Both options use a single job with `runs-on: self-hosted`. Neither requires Cloudflare. [Setup, access checks and Docker troubleshooting](docs/operations.md#share-fixed-runners)

![Fixed runner assignments and queues by repository](docs/screenshots/fixed-projects.png)

### Auto routing

Choose a personal or organization account and a runner policy, then click **Connect GitHub**. Approve your own private GitHub App, choose **Only select repositories** and click **Install**. Review the repositories and limits before choosing **Save to Keychain and start**.

The App needs repository **Administration read/write**, **Actions read** and **Metadata read**. GitHub Auto and the organization pool add **Variables read/write**. The organization pool also reads **organization Administration** for budget and usage checks. You review and commit the workflow on GitHub, so MiniRunner needs no workflow write access. Choose **Existing App or advanced setup** for other credentials. [Permissions and approval guide](docs/organization-approval.md)

**Existing connections stay in place.** Under **Existing App or advanced setup**, choose [Use a team App](docs/organization-approval.md#pre-registered-team-app) or [Use a public App link](docs/organization-approval.md#public-app-for-independent-accounts). A public App publisher can administer every repository granted to the App on GitHub. Only use a trusted publisher. In the CLI, `--shared` explicitly selects a bundled shortcut or asks for a public App link. [Switching and revocation](docs/organization-approval.md#switching-an-existing-connection)

### Run a first check

After setup, **Workflow → First run** opens. Choose a repository, select **Copy & open GitHub editor** and review the file. If the editor is empty, paste the copied YAML. Commit `.github/workflows/minirunner.yml` to the default branch.

Click **Check latest run** for the result and a link to the logs. This check prints the runner name, operating system and architecture without checking out repository code. Repeat it from **Actions → MiniRunner check → Run workflow**.

![Open the GitHub editor, copy YAML or check the latest run](docs/screenshots/router.png)

### Run existing CI on this Mac

Fixed mode uses `runs-on: self-hosted`. The following example applies to **Auto routing → This Mac only**.

Replace a job’s `runs-on` line. For a custom label, copy it from **Workflow → Existing CI**. [Local workflow example](examples/ci-workflow.yml)

```yaml
runs-on: minirunner-linux
```

## Free runner pool

Choose **Organization → Free pool** for trusted private repositories. Set [blocking $0 limits](docs/operations.md#free-runner-pool) for each service you want to use. Copy the following line from **Workflow → Existing CI**.

```yaml
runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}
```

The Mac publishes a runner label in the repository variable `MINIRUNNER`. It prefers this Mac (two slots by default), then eligible GitHub and Blacksmith runners, and finally the self-hosted queue. No extra routing job is required while the Mac publishes the label. Personal pools use `runs-on: self-hosted` for local execution only.

**Optional offline routing** requires a separately deployed [Cloudflare Worker](cloudflare/standby/README.md) and **Runner priority → Offline standby → Enable signal**. The Worker checks every minute for a clean shutdown or a heartbeat older than 90 seconds. It can update the label for new jobs after checking spending limits and the queue. Standby is off by default.

Concurrent jobs can read the same value. Queued jobs keep their label and a crash or failed sync can leave the last value in place. Check which other self-hosted runners can accept these jobs. [Single-job example](examples/free-pool.yml) · [Limits and shutdown](docs/operations.md#free-runner-pool)

![Runner availability and the next confirmed destination](docs/screenshots/pool.png)

## GitHub Auto

Select **GitHub Auto** and wait until Overview shows free slots shared with GitHub. From **Workflow → Existing CI**, save the [reusable workflow](.github/workflows/choose-runner.yml) as `.github/workflows/choose-runner.yml` in the same repository. Add a `route` job, include `route` in the build's existing `needs` list and change `runs-on`. Keep your own build steps.

```yaml
jobs:
  route:
    uses: ./.github/workflows/choose-runner.yml
  build:
    needs: route
    runs-on: ${{ needs.route.outputs.runner }}
    steps:
      - run: echo "$RUNNER_NAME"
```

- **One job** runs on your Mac when a slot is available. [Single-job example](examples/github-auto.yml)
- **Parallel jobs** share one decision. With two free slots and five jobs, the Mac gets two and GitHub gets three. Split tests using the zero-based `matrix.shard` in the [matrix example](examples/github-auto-matrix.yml). Keep deployments outside the matrix.
- **Offline or stale** signals older than 90 seconds send new work to GitHub. Missing, malformed or mismatched data stops the routing check.

![Save the router and copy single-job or matrix examples](docs/screenshots/router-existing.png)

Auto needs no Cloudflare service, ledger or billing token. It has no spending limit. Separate workflows can see the same free slots. The Mac enforces its local cap, so excess jobs may wait. Jobs [already queued for a particular label](https://docs.github.com/en/actions/reference/runners/self-hosted-runners) do not migrate automatically.

## Terminal setup

For an installed app, use the first line to expose the bundled CLI in your shell. To install the CLI from source, run `cargo install --locked --path crates/minirunner` at the MiniRunner root.

```sh
export PATH="/Applications/MiniRunner.app/Contents/MacOS:$PATH"
gh auth login
minirunner connect --fixed acme/private-web --count 4
```

Replace `acme/private-web` with your repository. Use `--count` with an integer from 1 to 8. Omitting it selects 2 on first setup and reuses the saved count afterwards.

On first use, `minirunner connect` without flags still creates a private App. For an organization pool, start with `minirunner connect --org acme --pool`. Use `--auto` for GitHub Auto. Run `minirunner connect` again to reuse saved settings. The supervisor runs in the foreground. Open another terminal in your private repository and set the same PATH if needed.

```sh
minirunner init --print   # Preview the test workflow
minirunner init           # Create .github/workflows/minirunner.yml
minirunner init --router  # Only for GitHub Auto in existing CI
```

`init` preserves existing files and leaves the commit and push to you. Use `--local`, `--pool` or `--auto` to override the test template without changing your Mac’s configuration.

## Operations

- **Cache → Settings** lets you choose a free space target and enroll folders. Below that target (30 GiB by default), Rust, Flutter, Next.js and Xcode build caches qualify after 24 hours. Enrolled macOS runners have a seven-day minimum for `.next` and pnpm dependencies. [Automatic cleanup and exclusions](docs/operations.md#automatic-disk-cleanup)
- **Overview** shows live activity and available slots. **Repositories** links each project to its workflow. Fixed runners accept consecutive jobs. Automatic runners exit and discard their workspaces after one job. The screenshots show native Rune views with sample data.
- **Pause** stops new local work. Auto workflows can continue to use GitHub-hosted runners. Quitting the dashboard leaves the supervisor running. Use `minirunner status` to check it or `minirunner stop` to drain and stop.
- Switch callers back to a fixed local label before disabling Auto. [Changing modes and troubleshooting](docs/operations.md#github-auto)
- For cross-repository reservations and a shared spending ledger, use [advanced Hybrid routing](docs/operations.md#routing). [Remote status](status/README.md#temporary-browser-check) · [MIT license](LICENSE)
