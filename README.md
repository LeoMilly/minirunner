<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Run private GitHub Actions jobs on your Apple silicon Mac.</strong><br>
A native Rune dashboard, a Rust supervisor and Linux runners on Colima.</p>
<p align="center"><a href="README.ko.md">한국어</a> · <a href="#quick-start">Quick start</a> · <a href="examples/ci-workflow.yml">Workflow</a> · <a href="docs/operations.md">Operations</a></p>

![Rune Overview with one active worker, one available slot and a limit of two](docs/screenshots/overview.png)

**Can this Mac take another build?** Yes. One worker is busy and the second is online and idle. Use `runs-on: minirunner-linux` to target this Mac. When both slots are busy, GitHub queues the next job.

*All seven screenshots come from the app's Rune views rendered with sample data. No live credentials or private build logs are shown.*

## Quick start

Install Rust and the Xcode command line tools on an Apple silicon Mac. From the repository root, run the following command to open the menu bar app.

```sh
cargo run --locked --release
```

For a drag-and-drop installer, run [the packaging script](scripts/package-macos.sh) or download the `MiniRunner-dmg` artifact from a successful [Release workflow](.github/workflows/release-macos.yml). See [build and signing](docs/operations.md#build).

### 1 · Choose the runtime

**Colima** is the default. With Homebrew installed, choose **Install and start Colima** to set up the Linux VM. If you already use Docker Desktop, start it and select **Docker Desktop** instead. MiniRunner passes the selected context to each Docker command.

![Setup with Colima selected and Docker Desktop available](docs/screenshots/setup.png)

### 2 · Connect GitHub and set limits

| Private repository | Worker budget |
| --- | --- |
| [![GitHub setup with an empty token field](docs/screenshots/github.png)](docs/screenshots/github.png) | [![Two worker slots at six gigabytes each](docs/screenshots/limits.png)](docs/screenshots/limits.png) |
| Enter `owner/repository` and a GitHub personal access token. MiniRunner stores it in the macOS Keychain. Use only repositories whose workflows and contributors you trust. | The example allows two 6 GB containers. Start with one 4 GB slot on a smaller Mac. Choose **Finish setup** and wait for **Free slots** to reach one. |

For a repository token, grant **Administration** and **Variables** read/write access and **Actions** read access on the selected private repository. [Organization setup and configuration](docs/operations.md#configure)

### 3 · Add one line to your job

Choose **Workflow → Copy runs-on** and replace the job's existing `runs-on` line. For a new workflow, save the [basic example](examples/ci-workflow.yml) as `.github/workflows/ci.yml` in your private repository.

```yaml
runs-on: minirunner-linux
```

GitHub selects an online, idle runner with this label. Jobs queue if the Mac is offline or all runners are busy. When switching from Router, remove `route` from the job's `needs` list and delete the `route` job once nothing depends on it.

![Workflow with Copy runs-on and the optional Router](docs/screenshots/router.png)

**What if four jobs arrive together?** By default, one idle runner takes a job. A second runner starts if resources allow, for up to two simultaneous jobs. GitHub assigns the remaining jobs as fresh runners come online. Arrival order is not guaranteed. Use `needs` to enforce dependencies within a workflow.

**Current limit / max** shows the live concurrency limit and your configured ceiling. As CPU load rises or available memory drops, MiniRunner reduces new admissions and lets running jobs finish.

### Optional · Split work across Mac, GitHub and Blacksmith

Use the [Router example](examples/router-workflow.yml) or merge the **Workflow → Copy Router jobs YAML** block into your workflow. It defaults to one job. To split four independent test shards in one run, follow these steps.

1. Set `JOB_COUNT` to `"4"` and partition the test command by `matrix.shard` (0–3). Avoid repeating a deployment.
2. Connect [Blacksmith](https://docs.blacksmith.sh/) to the repository and set the GitHub Actions variables `MINIRUNNER_BLACKSMITH=true` and `MINIRUNNER_GITHUB_SLOTS=1`.
3. With two idle slots and sufficient estimated GitHub credit, two shards run locally, one on GitHub and one on Blacksmith. Missing or insufficient credit sends the GitHub shard to Blacksmith too. With Blacksmith disabled, remaining shards wait for the Mac.

**Replace older Router workflows with the current example.** The route job runs on the Mac and waits if it is offline. Personal repositories need **Plan read** permission on the token. Estimates use the [GitHub Free allowance](https://docs.github.com/en/billing/reference/product-usage-included). Reporting lag and concurrent runs can exceed it. Enable stop usage on your GitHub Actions budget to block overages. Blacksmith bills separately. [Scheduling details](docs/operations.md#routing)

## Watch a job finish

Push to `main` and compare `RUNNER_NAME` in the example build log with **Workers**. Here `w1` is running `next-build` and `w2` is idle. Choose **Pause** to stop offering new slots while active jobs finish. **Resume** restores the idle pool.

![Workers showing the build and an idle runner](docs/screenshots/workers.png)

Each ephemeral runner handles one job. After it exits, MiniRunner removes its workspace. **Cache** shows reusable entries and locks. Cleanup skips paths that a worker is using.

![Cache sizes and active locks](docs/screenshots/cache.png)

Closing the dashboard leaves the supervisor running. Use `minirunner stop` to drain and shut it down. [CLI, runtime settings and tests →](docs/operations.md) · [MIT](LICENSE)
