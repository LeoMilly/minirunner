# MiniRunner

Menu-bar app for a Mac that hosts a few GitHub Actions runners, keeps a shared LRU cache warm, and publishes one GitHub Actions variable so every job picks a runner before it starts. The same binary installs Colima from the command line, with no window.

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

The app pushes it when free slots or the overflow label change, and again every 120 seconds. Overflow uses the `github_free` provider while included minutes stay under `monthly_cap_percent` (default 80). At the cap it uses the next `label` provider, such as Blacksmith. Those providers need no API key. A missing or stale value (older than 300 seconds) falls through to the first non-local label.

Copy the route job from the Router tab, or start from [`examples/ci-workflow.yml`](examples/ci-workflow.yml). The job reads `vars.MINIRUNNER_STATE` and the build job uses `runs-on: ${{ needs.route.outputs.runner }}`.

## Build

```bash
cargo build -p minirunner-app --release
./target/release/minirunner status
./target/release/minirunner install
./target/release/minirunner
```

`cargo test -p minirunner-core` runs the core on Linux and on a Mac. `minirunner install` and `minirunner status` do not open a window. `minirunner` opens the Rune menu bar app.

The setup wizard and the Overview tab register a LaunchAgent for you. The toggle writes `~/Library/LaunchAgents/com.minirunner.app.plist` with `KeepAlive`, `RunAtLoad`, and a 5 second `ThrottleInterval`, then runs `launchctl bootstrap`. Turning it off boots the job out and deletes the plist. `onboarding_completed` stays false until that wizard finishes. Older config files that omit the key still load.

The same plist can be installed by hand:

```bash
cp resources/com.minirunner.app.plist ~/Library/LaunchAgents/
launchctl bootstrap gui/$UID ~/Library/LaunchAgents/com.minirunner.app.plist
```

`KeepAlive` and `RunAtLoad` bring it back within a few seconds. Install the `.app` at `/Applications/MiniRunner.app` first. The unsigned DMG from `.github/workflows/release-macos.yml` is enough for a machine you administer. Set `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, and `APPLE_SIGNING_IDENTITY` on the repository when you want the workflow to sign it.

---

# MiniRunner (한국어)

Mac에서 GitHub Actions self-hosted runner 몇 개를 메뉴 막대로 돌리는 앱입니다. 공유 캐시는 LRU로 유지하고, 잡이 시작되기 전에 GitHub Actions 변수 하나로 러너를 고릅니다. 같은 실행 파일이 창 없이 Colima를 설치합니다.

Rust 핵심은 `crates/minirunner-core`에 있습니다. `crates/minirunner-host`가 Colima 설치, 환경 확인, 감독 루프를 맡고, `crates/minirunner`가 CLI와 Rune 대시보드입니다. 창을 닫아도 메뉴 막대는 남습니다. Rune 앱을 종료해도 별도 CLI 데몬이 계속 실행됩니다. `minirunner stop`은 새 작업 수락을 중지하고 진행 중인 작업이 끝난 뒤 데몬을 종료합니다. `minirunner start`로 직접 실행할 수도 있습니다. Tauri 버전은 앱 안에서 감독 루프를 실행하며, 작업 디렉터리 하나에 감독 프로세스 하나만 허용합니다.

## Mac

- Apple Silicon Mac, macOS 12 이상. 워커 메모리 한도는 이 머신의 RAM에서 계산합니다.
- Linux 러너는 Colima. 이미 실행 중인 Docker Desktop이나 OrbStack도 됩니다. `minirunner install` 또는 설정 창에서 Colima를 설치하고 시작할 수 있습니다.
- 비공개 GitHub 저장소 또는 조직. 공개 저장소는 거절합니다
- GitHub App(조직 Actions 변수, self-hosted runner, 결제 조회) 또는 같은 권한의 fine-grained PAT

Linux 컨테이너 메모리는 `container_memory_gb × max_concurrent`입니다. 기본값은 6GB × 2입니다. 호스트는 OS와 다른 앱이 이미 쓰는 양을 뺀 가용 RAM을 재고, 1GB를 남긴 값을 넘기면 설정을 거절합니다. 실행 중에도 그 메모리가 남아 있을 때만 워커를 더 띄웁니다. `min_idle`은 따뜻하게 유지할 러너 수, `max_idle`은 그 상한, `max_concurrent`는 전체 상한입니다. Node 빌드에는 `NODE_OPTIONS=--max-old-space-size`가 들어갑니다.

## 설정

파일은 `~/.config/minirunner/config.toml`입니다. 처음 실행하면 기본값이 써집니다. 비밀은 이 파일에 넣지 않습니다. PAT와 GitHub App 개인 키는 macOS 키체인입니다(서비스 `com.minirunner.app`, 계정 `github_pat`, `github_app_private_key`). App ID와 Installation ID는 비밀이 아니라서 설정 파일에 있습니다.

스케일링은 CPU 80% 이상 또는 메모리 압력이 `warn`인 샘플이 3번 연속이면 새 작업을 멈춥니다. 디스크 여유 공간이 12GB 미만이면 새 워커를 바로 멈춥니다. 캐시는 `~/Library/Application Support/MiniRunner/cache` 아래 pnpm, npm, Yarn, `.next`, Cargo, Go, pip, DerivedData, Homebrew, CocoaPods, SPM을 두고, 잡이 끝나면 `_work`를 지웁니다. 14일보다 오래됐거나, 합이 30GB를 넘거나, 볼륨 여유 공간이 25GB 미만이면 가장 오래 안 쓴 항목부터 지웁니다. 실행 중인 잡이 쓰는 경로는 남깁니다.

## 라우팅

`MINIRUNNER_STATE` JSON은 `free_slots`, `mac_label`, `overflow_label`, `updated_at`입니다. 빈 슬롯이나 overflow 라벨이 바뀌면 즉시 올리고, 120초마다 한 번 더 올립니다. 포함된 분 사용량이 `monthly_cap_percent`(기본 80%) 미만이면 overflow는 `github_free`입니다. 한도에 닿으면 다음 `label` 제공자(예: Blacksmith)로 넘어갑니다. 그 제공자의 API 키는 필요 없습니다. 값이 없거나 300초보다 오래되면 첫 번째 비로컬 라벨로 갑니다.

Router 탭에서 route job YAML을 복사하거나 [`examples/ci-workflow.yml`](examples/ci-workflow.yml)을 비공개 저장소 워크플로로 넣으면 됩니다. route 잡은 `vars.MINIRUNNER_STATE`를 읽고, build 잡은 `runs-on: ${{ needs.route.outputs.runner }}`를 씁니다.

## 빌드

```bash
cargo build -p minirunner-app --release
./target/release/minirunner status
./target/release/minirunner install
./target/release/minirunner
```

`cargo test -p minirunner-core`는 Linux와 Mac에서 핵심 크레이트를 검사합니다. `minirunner install`과 `minirunner status`는 창을 열지 않습니다. `minirunner`는 Rune 메뉴 막대 앱을 엽니다.

초기 설정 마법사와 Overview의 자동 재시작 토글이 LaunchAgent를 등록합니다. `KeepAlive`, `RunAtLoad`, `ThrottleInterval` 5초가 들어 있는 `~/Library/LaunchAgents/com.minirunner.app.plist`를 쓰고 `launchctl bootstrap`까지 실행합니다. 끄면 bootout 후 plist를 지웁니다. `onboarding_completed`는 마법사를 끝내기 전에는 false입니다. 그 키가 없는 예전 설정 파일도 그대로 읽습니다.

같은 plist를 손으로 넣으려면:

```bash
cp resources/com.minirunner.app.plist ~/Library/LaunchAgents/
launchctl bootstrap gui/$UID ~/Library/LaunchAgents/com.minirunner.app.plist
```

`KeepAlive`와 `RunAtLoad`가 몇 초 안에 다시 실행합니다. 먼저 `/Applications/MiniRunner.app`에 설치합니다. `.github/workflows/release-macos.yml`의 서명 없는 DMG로 본인 Mac에는 충분합니다. 서명이 필요하면 저장소 시크릿 `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`를 넣습니다.


## Runner operations

Complete onboarding before starting workers. Use trusted private repositories. Organization mode requires a private-only default runner group or a private-only group named `MiniRunner` with public repositories disabled. Pause and drain before changing targets, credentials, Docker contexts or labels.

Linux uses the official runner image pinned by digest. Keep that digest up to date. Install any build tools your workflow needs. Repository caches are separated by repository and OS. Organization workers use disposable caches. Native macOS requires an unpacked runner under `~/.local/share/minirunner/actions-runner`. Each worker gets a separate copy and HOME, but native jobs still run as the logged-in OS user. Use a dedicated account and machine for trusted workloads.

Only an online, idle GitHub runner counts as free. A routing variable is a snapshot and cannot reserve a slot across simultaneous workflow runs. The monthly compute amount uses GitHub's reported net charges for Actions minutes when available. Repository mode does not retrieve organization billing.

### Opt-in tests

Use Docker Desktop on an ARM64 Mac. The first command checks mounts and job hooks without network access inside the container. For the live test, copy [the smoke workflow](examples/smoke.yml) to `.github/workflows/smoke.yml` on the default branch of a dedicated private repository. The GitHub CLI account needs permissions to manage runners, dispatch workflows and write Actions variables. The test replaces `MINIRUNNER_STATE`, runs a real job, simulates a supervisor restart during drain and verifies cleanup. It prints the temporary directory for diagnostics if interrupted.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
