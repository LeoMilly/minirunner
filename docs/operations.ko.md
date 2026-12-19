[← 한국어 안내](../README.ko.md)

# 운영 가이드

Rust 핵심은 `crates/minirunner-core`에 있습니다. `crates/minirunner-host`가 Colima 설치, 환경 확인, 감독 루프를 맡고, `crates/minirunner`가 CLI와 Rune 대시보드입니다. 창을 닫아도 메뉴 막대는 남습니다. Rune 앱을 종료해도 별도 CLI 데몬이 계속 실행됩니다. `minirunner stop`은 새 작업 수락을 중지하고 진행 중인 작업이 끝난 뒤 데몬을 종료합니다. `minirunner start`로 직접 실행할 수도 있습니다. Tauri 버전은 앱 안에서 감독 루프를 실행하며, 작업 디렉터리 하나에 감독 프로세스 하나만 허용합니다.

## Mac

- Apple Silicon Mac, macOS 12 이상. 워커 메모리 한도는 이 머신의 RAM에서 계산합니다.
- Linux 러너는 Colima. 이미 실행 중인 Docker Desktop이나 OrbStack도 됩니다. `minirunner install` 또는 설정 창에서 Colima를 설치하고 시작할 수 있습니다.
- 비공개 GitHub 저장소 또는 조직. 공개 저장소는 거절합니다
- GitHub App(조직 Actions 변수, self-hosted runner, 결제 조회) 또는 같은 권한의 fine-grained PAT

Linux 컨테이너 메모리는 `container_memory_gb × max_concurrent`입니다. 기본값은 6GB × 2입니다. 호스트는 OS와 다른 앱이 이미 쓰는 양을 뺀 가용 RAM을 재고, 1GB를 남긴 값을 넘기면 설정을 거절합니다. 실행 중에도 그 메모리가 남아 있을 때만 워커를 더 띄웁니다. `min_idle`은 대기 상태로 유지할 러너 수, `max_idle`은 그 상한, `max_concurrent`는 전체 상한입니다. Node 빌드에는 `NODE_OPTIONS=--max-old-space-size`가 들어갑니다.

## 설정

파일은 `~/.config/minirunner/config.toml`입니다. 처음 실행하면 기본값이 써집니다. 비밀은 이 파일에 넣지 않습니다. PAT와 GitHub App 개인 키는 macOS 키체인입니다(서비스 `com.minirunner.app`, 계정 `github_pat`, `github_app_private_key`). App ID와 Installation ID는 비밀이 아니라서 설정 파일에 있습니다.

스케일링은 CPU 80% 이상 또는 메모리 압력이 `warn`인 샘플이 3번 연속이면 새 작업을 멈춥니다. 디스크 여유 공간이 12GB 미만이면 새 워커를 바로 멈춥니다. 캐시는 `~/Library/Application Support/MiniRunner/cache` 아래 pnpm, npm, Yarn, `.next`, Cargo, Go, pip, DerivedData, Homebrew, CocoaPods, SPM을 두고, 잡이 끝나면 `_work`를 지웁니다. 14일보다 오래됐거나, 합이 30GB를 넘거나, 볼륨 여유 공간이 25GB 미만이면 가장 오래 안 쓴 항목부터 지웁니다. 실행 중인 잡이 쓰는 경로는 남깁니다.

## 라우팅

`MINIRUNNER_STATE` JSON은 `free_slots`, `mac_label`, `overflow_label`, `updated_at`입니다. 빈 슬롯이나 overflow 라벨이 바뀌면 즉시 올리고, 120초마다 한 번 더 올립니다. 포함된 분 사용량이 `monthly_cap_percent`(기본 80%) 미만이면 overflow는 `github_free`입니다. 한도에 닿으면 다음 `label` 제공자(예: Blacksmith)로 넘어갑니다. 그 제공자의 API 키는 필요 없습니다. 300초가 지난 값도 overflow 라벨은 사용할 수 있습니다. 값이 없거나 해석할 수 없으면 워크플로의 기본 라벨을 씁니다.

Router 탭에서 route job YAML을 복사하거나 [`examples/ci-workflow.yml`](../examples/ci-workflow.yml)을 비공개 저장소 워크플로로 넣으면 됩니다. route 잡은 `vars.MINIRUNNER_STATE`를 읽고, build 잡은 `runs-on: ${{ needs.route.outputs.runner }}`를 씁니다.

## 빌드

```bash
cargo build -p minirunner-app --release
./target/release/minirunner status
./target/release/minirunner install
./target/release/minirunner
```

`cargo test -p minirunner-core`는 Linux와 Mac에서 핵심 크레이트를 검사합니다. `minirunner install`과 `minirunner status`는 창을 열지 않습니다. `minirunner`는 Rune 메뉴 막대 앱을 엽니다.

Tauri 앱의 설정 마법사 또는 개요 탭에서 자동 재시작을 켜면 LaunchAgent를 등록합니다. `KeepAlive`, `RunAtLoad`, `ThrottleInterval` 5초가 들어 있는 `~/Library/LaunchAgents/com.minirunner.app.plist`를 쓰고 `launchctl bootstrap`까지 실행합니다. 끄면 bootout 후 plist를 지웁니다. `onboarding_completed`는 마법사를 끝내기 전에는 false입니다. 그 키가 없는 예전 설정 파일도 그대로 읽습니다.

같은 plist를 손으로 넣으려면:

```bash
cp resources/com.minirunner.app.plist ~/Library/LaunchAgents/
launchctl bootstrap gui/$UID ~/Library/LaunchAgents/com.minirunner.app.plist
```

`KeepAlive`와 `RunAtLoad`가 몇 초 안에 다시 실행합니다. 먼저 `/Applications/MiniRunner.app`에 설치합니다. 릴리스 워크플로는 DMG를 아티팩트로 업로드합니다. 서명이 필요하면 저장소 시크릿 `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`를 넣습니다.

## 운영 시 주의할 점

- 조직 모드에서는 공개 저장소 접근이 차단된 비공개 전용 기본 러너 그룹 또는 같은 조건을 만족하는 `MiniRunner` 그룹이 필요합니다. 대상 저장소, 인증 정보, Docker 컨텍스트나 라벨을 바꾸기 전에 일시정지하고 모든 작업이 끝날 때까지 기다리세요.
- Linux는 다이제스트로 고정한 공식 러너 이미지를 사용합니다. 필요한 빌드 도구는 워크플로에서 설치하세요. 저장소 모드의 캐시는 저장소와 OS별로 분리되며, 조직 모드는 작업마다 별도의 임시 캐시를 씁니다.
- macOS 네이티브 모드는 `~/.local/share/minirunner/actions-runner`에 압축을 푼 러너가 필요합니다. 각 워커의 실행 폴더와 HOME은 분리되지만 로그인한 사용자의 권한으로 실행됩니다. 신뢰하는 작업만 전용 계정에서 실행하세요.
- 월간 실행 비용은 GitHub가 제공한 Actions 실행 시간 항목의 할인 후 청구액입니다. 저장소 모드에서는 조직 결제 정보를 조회하지 않습니다.

### 선택적 통합 테스트

Apple Silicon Mac의 Docker Desktop에서 실행합니다. 첫 명령은 컨테이너 내부의 네트워크를 끄고 마운트와 훅을 검사합니다. 두 번째 명령은 실제 GitHub 작업을 실행합니다. 신뢰할 수 있는 전용 비공개 저장소 기본 브랜치에 [테스트 워크플로](../examples/smoke.yml)를 `.github/workflows/smoke.yml`로 저장하세요. GitHub CLI 계정에는 러너 관리, 워크플로 실행, Actions 변수 쓰기 권한이 필요합니다. 테스트는 `MINIRUNNER_STATE` 값을 덮어쓰며 작업 중 감독 루프를 다시 시작해 복구와 정리를 확인합니다.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
