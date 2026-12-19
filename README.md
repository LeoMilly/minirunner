<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Run private GitHub Actions jobs on your Apple silicon Mac.</strong><br>
A native Rune dashboard, a Rust supervisor and Linux runners on Colima.</p>
<p align="center"><a href="README.ko.md">한국어</a> · <a href="#quick-start">Quick start</a> · <a href="examples/ci-workflow.yml">Workflow</a> · <a href="docs/operations.md">Operations</a></p>

![Rune Overview with one active worker, one available slot and a limit of two](docs/screenshots/overview.png)

**Can this Mac take another build?** Yes. One worker is busy and the second is online and idle. The next routed job can use `minirunner-linux`. If both slots are occupied, the workflow selects `ubuntu-latest`.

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

### 3 · Route the first build

Open **Router → Copy workflow YAML**. For a new workflow, save the [complete example](examples/ci-workflow.yml) as `.github/workflows/ci.yml` in your private repository. For an existing workflow, merge the `route` job under `jobs` and add the following fields to each routed job.

```yaml
needs: route
runs-on: ${{ needs.route.outputs.runner }}
```

![Router showing the state variable, local and hosted labels and Copy workflow YAML](docs/screenshots/router.png)

The `route` job runs on GitHub and reads `MINIRUNNER_STATE`. It selects the Mac only when the local label matches, the state is fresh and a slot is free. The default timeout is five minutes. A slot is not reserved until GitHub assigns the job.

> **Upgrading?** Replace older route jobs with the current example to remove old provider labels. GitHub-hosted routing and fallback jobs can consume included minutes or incur charges. MiniRunner does not enforce a spending cap.

## Watch a job finish

Push to `main` and compare `RUNNER_NAME` in the example build log with **Workers**. Here `w1` is running `next-build` and `w2` is idle. Choose **Pause** to stop offering new slots while active jobs finish. **Resume** restores the idle pool.

![Workers showing the build and an idle runner](docs/screenshots/workers.png)

Each ephemeral runner handles one job. After it exits, MiniRunner removes its workspace. **Cache** shows reusable entries and locks. Cleanup skips paths that a worker is using.

![Cache sizes and active locks](docs/screenshots/cache.png)

Closing the dashboard leaves the supervisor running. Use `minirunner stop` to drain and shut it down. [CLI, runtime settings and tests →](docs/operations.md) · [MIT](LICENSE)
