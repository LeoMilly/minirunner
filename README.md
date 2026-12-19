<p align="center"><img src="src-tauri/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Run private GitHub Actions jobs on your Mac.</strong><br>
Use a local runner when a slot is free. Send the next build to another runner when the Mac is busy.</p>
<p align="center"><a href="README.ko.md">한국어</a> · <a href="#quick-start">Quick start</a> · <a href="examples/ci-workflow.yml">Example workflow</a> · <a href="docs/operations.md">Operations</a></p>

![Overview showing CPU, memory and disk history, one active job and one available slot](docs/screenshots/en/overview.png)

**Reading the dashboard** · Two workers are online. One is building and the other can take a job. The graphs show recent resource use. The colored bar counts today's jobs by provider.

*These are captures of the Tauri dashboard in Preview mode. The repository, jobs, usage and billing figures are examples.*

## How a build finds a runner

1. MiniRunner starts an ephemeral runner and waits for GitHub to report it **online and idle**. It publishes the number of free slots and runner labels to the Actions variable `MINIRUNNER_STATE`.
2. A small `route` job runs on `ubuntu-latest`. It chooses the Mac when the state is fresh and a slot is free. Otherwise it selects the overflow label or the workflow fallback.
3. The runner takes one job. After the runner exits, MiniRunner removes its workspace and replenishes the idle pool. Repository caches can survive the build.

## Quick start

Use an Apple silicon Mac running macOS 12 or later and a **trusted private repository**. For Linux jobs, start Colima, Docker Desktop or OrbStack. To run the pictured dashboard from source, install Rust, Node.js and the Xcode command line tools, then run these commands in the repository root.

```sh
npm ci
npm run tauri dev
```

The [release workflow](.github/workflows/release-macos.yml) also builds an Apple silicon DMG. The [Rune dashboard and CLI](docs/operations.md#build) use a separate supervisor and have a different interface.

### 1 · Check the Mac and connect GitHub

In **Environment**, check disk space and confirm that your chosen runtime is running. The example shows Colima before installation. Use **Install and start Colima** if you need it.

<details>
<summary>View the environment checks</summary>

![Setup wizard checking macOS, RAM, disk and Linux runtimes](docs/screenshots/en/setup.png)

</details>

| Connect a private repository | Set the worker budget |
| :--- | :--- |
| [![Repository scope and GitHub connection options](docs/screenshots/en/connect.png)](docs/screenshots/en/connect.png) | [![Two slots with a 4 GB memory limit per container](docs/screenshots/en/limits.png)](docs/screenshots/en/limits.png) |
| Choose **Repository**, enter `owner/repo`, then select **Connect GitHub**. Install the app on the target repository and use **Test connection**. | Choose the Linux runtime you started. The example allows two 4 GB containers. On a smaller Mac, start with **Light** for one 4 GB slot. |

### 2 · Add routing to the workflow

On **Workflow**, choose **Copy YAML**, then finish setup. For a new workflow, save the [complete example](examples/ci-workflow.yml) as `.github/workflows/ci.yml` in your private repository. For an existing workflow, merge the `route` job under the existing `jobs` key. Add these fields to each job you want to route.

```yaml
jobs:
  # Keep the route job from the example here.
  build:
    needs: route
    runs-on: ${{ needs.route.outputs.runner }}
    steps:
      - run: echo "Running on $RUNNER_NAME"
```

<details>
<summary>View the YAML and auto-restart controls</summary>

![Workflow step with Copy YAML, auto-restart and the button to finish setup](docs/screenshots/en/yaml.png)

</details>

### 3 · Verify the first build

Wait for **Overview → Free slots** to reach at least one. Click **Sync Now**, then push to `main` in the private repository. In GitHub Actions, open the build log and compare `RUNNER_NAME` with the worker ID. In the example below, `w1` is running `next-build` and `w2` is idle.

![Workers showing the active build, idle runner and memory limits](docs/screenshots/en/workers.png)

**Try pausing during a build.** MiniRunner publishes zero free slots and lets the current job finish. Select **Resume** when you want the Mac to accept work again.

## Where the next job goes

![Router showing the local Mac, GitHub-hosted runner and an optional external provider](docs/screenshots/en/router.png)

**Router** lists providers in priority order. Here the first overflow label is `ubuntu-latest`. When billing data is available and the configured threshold is reached, the next provider can take over. Only add labels you can actually run. Repository mode does not fetch organization billing.

> Routing uses a snapshot. Concurrent workflows can choose the same slot. Once GitHub queues a job for a label, a later change to the variable will not move that job.

## What remains after a build

![Cache usage by package manager, locked entries and cleanup limits](docs/screenshots/en/cache.png)

**Cache** shows which tools use the most space. In this example, pnpm is locked while a worker uses it. Cleanup skips locked entries and removes older eligible entries first. Repository caches are separated by repository and OS. Organization workers use disposable caches.

[Configuration, CLI commands and integration tests →](docs/operations.md) · [MIT license](LICENSE)
