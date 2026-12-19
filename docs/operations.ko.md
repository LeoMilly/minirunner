[← MiniRunner](../README.ko.md)

# 운영 가이드

## 빌드

Apple Silicon Mac에서 Rust 안정 버전과 Xcode 명령줄 도구를 설치하고 저장소 루트에서 실행하세요.

```sh
cargo test --locked --workspace
cargo build --locked --release -p minirunner-app
rustup target add aarch64-apple-darwin
scripts/package-macos.sh
```

설치 파일은 `target/aarch64-apple-darwin/release/MiniRunner-arm64.dmg`입니다. 기본값은 임시 서명입니다. Developer ID로 서명하려면 `APPLE_SIGNING_IDENTITY`를 설정하세요. [릴리스 워크플로](../.github/workflows/release-macos.yml)에는 Base64로 인코딩한 P12 인증서와 암호를 각각 `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`로 추가합니다. 스크립트에 Apple 공증 단계는 없습니다.

[scripts/capture-rune.sh](../scripts/capture-rune.sh)를 실행하면 디버그 빌드에서 예시 데이터로 README용 Rune 화면 7장을 다시 만듭니다.

## 설정

Rune 앱에서 비공개 저장소와 세분화된 개인 액세스 토큰으로 초기 설정을 완료하세요. 조직용으로는 `[github]`에 `scope = "org"`와 조직 계정명인 `target`을 설정하고 자체 호스팅 러너와 Actions 변수 관리 권한을 부여하세요. 토큰과 GitHub App 개인 키는 macOS 키체인의 `com.minirunner.app` 서비스에 각각 `github_pat`, `github_app_private_key`로 보관합니다. GitHub App 인증에는 같은 설정 섹션에 `auth_mode = "github_app"`, `app_id`, `installation_id`도 필요합니다.

런타임 변경 전에는 **Pause**를 누르고 작업이 끝나면 앱과 감독 프로세스를 종료하세요. `~/.config/minirunner/config.toml`의 기존 섹션을 수정합니다. 이전 런타임 값이 지원되지 않으면 `colima`(기본값) 또는 `docker`(Docker Desktop)로 교체하세요. 선택한 런타임을 먼저 시작한 뒤 앱을 다시 여세요. Docker 명령에는 각각 `colima` 또는 `desktop-linux` 컨텍스트를 지정합니다.

```toml
[runners]
linux_runtime = "colima" # colima | docker
os_mode = "linux" # linux | macos | both
max_concurrent = 2
container_memory_gb = 6
min_idle = 1
max_idle = 2
```

이 설정은 컨테이너에 최대 12GB를 할당합니다. 여유 메모리가 부족하면 동시 실행 수나 워커당 메모리를 줄이세요. 리소스가 충분하면 설정한 범위 안에서 유휴 워커를 유지합니다. 공유 캐시는 `~/Library/Application Support/MiniRunner/cache`에 저장됩니다.

## 감독 프로세스

메뉴 막대 앱이 별도 Rust 감독 프로세스를 시작합니다. 앱을 종료해도 계속 실행됩니다. 아래에서 상태 확인, 작업 완료 후 종료, 포그라운드 시작 중 필요한 명령을 선택하세요.

```sh
./target/release/minirunner status
./target/release/minirunner stop
./target/release/minirunner start
```

로그인 시 자동 실행하려면 응용 프로그램 폴더에 앱을 설치하고 [LaunchAgent 파일](../resources/com.minirunner.app.plist)을 `~/Library/LaunchAgents/`에 복사한 뒤 다시 로그인하세요. KeepAlive 설정으로 앱이 종료되면 자동으로 다시 열립니다.

## 라우팅

기본 [워크플로](../examples/ci-workflow.yml)는 `runs-on: minirunner-linux`로 유휴 러너를 기다립니다. 아래 내용은 GitHub 호스팅 러너로 자동 전환할 때만 적용됩니다.

기존 라우팅 작업을 [최신 예제](../examples/router-workflow.yml)로 교체하세요. 이전 외부 제공자 설정은 무시합니다. 워크플로는 `MINIRUNNER_STATE`에서 여유 슬롯, 로컬 라벨, 갱신 시간을 확인합니다. Mac을 사용할 수 없으면 지정한 GitHub 호스팅 러너로 보냅니다. 라우팅과 호스팅 빌드 모두 비용이 발생할 수 있습니다.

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
