[← MiniRunner](../README.ko.md)

# 운영 가이드

처음 연결하는 분은 [운영 방식 선택과 첫 실행](getting-started.ko.md#github-등록)부터 시작하세요. [배정 원리](getting-started.ko.md#배정-원리)에는 Mac 전용, 무료 러너 풀, GitHub 자동 배정의 차이를 예시로 정리했습니다.

## 빌드

Apple Silicon Mac에서 Rust 안정 버전과 Xcode 명령줄 도구를 설치하고 저장소 루트에서 실행하세요.

```sh
cargo test --locked --workspace
cargo build --locked --release -p minirunner-app
rustup target add aarch64-apple-darwin
scripts/package-macos.sh
```

설치 파일은 `target/aarch64-apple-darwin/release/MiniRunner-arm64.dmg`입니다. 기본값은 임시 서명입니다. Developer ID로 서명하려면 `APPLE_SIGNING_IDENTITY`를 설정하세요. [릴리스 워크플로](../.github/workflows/release-macos.yml)에는 Base64로 인코딩한 P12 인증서와 암호를 각각 `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`로 추가합니다. 풀 리퀘스트 빌드는 임시 서명을 사용합니다. 기존 DMG를 보존하려면 `MINIRUNNER_DMG_PATH`에 다른 출력 경로를 지정하세요.

**Apple 공증은 별도 실행입니다.** 기본 빌드와 CI에서는 Apple에 파일을 제출하지 않습니다. 배포 승인을 받고 Developer ID Application 서명 ID와 기존 notarytool 키체인 프로필을 준비한 경우에만 `scripts/package-macos.sh --notarize PROFILE`을 실행하세요. 이 명령은 Apple에 서명된 DMG를 제출하고 승인 후 티켓 첨부와 검증, Gatekeeper 검사 및 체크섬 검증을 수행합니다. 승인되지 않으면 기존 DMG를 교체하지 않습니다. 공증 로그의 경고도 확인하세요. [Apple 배포 전 공증 안내](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)

[scripts/capture-rune.sh](../scripts/capture-rune.sh)를 실행하면 디버그 빌드에서 예시 데이터로 한국어와 영어 Rune 화면을 다시 만듭니다.

## 설정

**이 Mac**에서 사용할 환경 하나를 고르세요. 처음에는 Docker가 응답하는 환경을 추천합니다. 저장한 뒤에는 다른 엔진이 실행 중이어도 선택한 환경을 유지합니다.

| 실행 환경 | 설치와 시작 | 연결 확인 |
| --- | --- | --- |
| Colima | [Homebrew](https://brew.sh)가 있으면 **Colima 설치 및 시작**을 누릅니다. 이미 설치했다면 **Colima 시작**을 누르세요. | `docker --context colima info` |
| [OrbStack](https://orbstack.dev/download) | **Homebrew 설치 확인**에서 OrbStack을 선택하거나 직접 다운로드합니다. 설치 후 **OrbStack 열기**를 누르고 처음 실행할 때의 설정을 마치세요. | `docker --context orbstack info` |
| Docker Desktop | 설치한 뒤 **Docker Desktop 열기**를 누릅니다. | `docker --context desktop-linux info` |

MiniRunner는 명령마다 컨텍스트를 직접 지정합니다. [OrbStack 자체가 처음 실행될 때 터미널의 기본 컨텍스트를 바꿀 수 있습니다.](https://docs.orbstack.dev/docker/) Mac에서 직접 Docker를 쓰는 다른 작업은 `docker context show`로 확인하세요.

터미널에서 `minirunner install --runtime orbstack`을 실행하면 필요할 때 [Homebrew로 OrbStack을 설치](https://formulae.brew.sh/cask/orbstack)하고 실행합니다. **고정 러너**는 `minirunner connect --runtime orbstack --fixed acme/web`, **자동 분산**은 `minirunner connect --runtime orbstack --pool`로 연결합니다.

재설치할 때는 `minirunner install --dry-run`으로 선택된 엔진을 먼저 확인하세요. `minirunner install`은 저장된 엔진을 사용하며, 설정이 없으면 Colima를 선택합니다. `--runtime`으로 다른 엔진을 설치해도 이미 연결된 러너는 이동하지 않습니다.

**도구 및 진단 → 도구 확인 및 설치**에서 패키지와 명령을 검토한 뒤 터미널에서 설치할 수 있습니다. **CI에서 Docker Compose 사용**을 켜면 이 Mac에서 Compose도 검사합니다. 설치가 끝나면 **다시 검사**를 누르세요. Mac에 설치한 Compose나 Buildx는 러너 컨테이너에 자동으로 설치되지 않습니다. 공개 이미지를 받지 못한다면 Docker의 `credsStore` 또는 `credHelpers`에 지정된 도우미가 PATH에 있는지 확인하세요. **컨테이너**에서 현재 실행 환경의 컨테이너를 볼 수 있습니다.

처음 설정할 때는 Mac의 여유 메모리와 Docker 엔진이 보고한 가상 머신 메모리 중 작은 값을 사용합니다. 가상 머신 정보를 읽을 수 없으면 Mac의 여유 메모리를 사용합니다. 1GB를 남긴 뒤 동시 작업 1~2개, 작업당 1~6GB를 추천합니다. 같은 가상 머신의 다른 컨테이너가 쓸 메모리도 고려해 **확인 및 시작**에서 한도를 조정하세요.

## 고정 러너 관리

**GitHub → 고정 러너**를 선택하고 **확인 및 시작**에서 1~8개 중 고르세요. 기본값은 2개입니다. 터미널에서 4개로 시작하려면 `minirunner connect --fixed acme/private-web --count 4`를 실행하세요. [GitHub CLI](https://cli.github.com/manual/gh_auth_login)에 저장소 관리자로 로그인하세요. [저장소 여러 곳과 조직 그룹](#여러-저장소-공유)도 연결할 수 있습니다. GitHub CLI는 시스템 자격 증명 저장소를 사용하며 사용할 수 없을 때는 파일에 저장할 수 있습니다. `gh auth status`로 로그인 정보를 확인하세요.

- **러너 수 변경**은 일시정지하고 모든 러너가 종료된 뒤 **러너 운영 방식 → 러너 수 변경**에서 진행합니다. 저장 후 **다시 시작**을 누르세요. 터미널에서는 같은 저장소에 위 명령을 사용합니다. 기존 연결에서 `--count`를 생략하면 저장된 수를 유지합니다. 워크플로는 바꾸지 않아도 됩니다.
- 선택한 수는 동시 실행 상한입니다. CPU가 일시정지 기준의 절반(기본 40%)에 이르면 상한을 단계적으로 낮춥니다. 메모리나 디스크가 부족해도 실행 수가 줄어듭니다. 직접 수를 줄이면 남는 등록과 인증 볼륨을 보관하고, 같은 저장소와 실행 환경에서 다시 늘릴 때 유효한 등록부터 재사용합니다.
- 등록할 때마다 [1시간짜리 토큰](https://docs.github.com/en/rest/actions/self-hosted-runners#create-a-registration-token-for-a-repository)을 발급받아 임시 컨테이너의 표준 입력으로 전달합니다. 작업을 실행하는 컨테이너는 별도로 시작합니다.
- 러너의 인증 파일은 실행 환경별 Docker 볼륨 `minirunner-mr-fixed-<식별자>-identity`에 남습니다. 이 볼륨을 복사하거나 다른 컴퓨터와 공유하지 마세요. `~/.config/minirunner/config.toml`에는 사용 중인 등록의 식별자만, `~/Library/Application Support/MiniRunner/work/fixed/`에는 등록 도중 중단돼도 이어갈 수 있는 식별자 기록을 둡니다.
- 작업이 끝나도 다음 작업이 같은 컨테이너를 사용할 수 있습니다. 일시정지하면 진행 중인 작업이 끝난 뒤 컨테이너와 작업 폴더를 정리합니다. 인증 볼륨과 저장소 캐시는 유지합니다. [신뢰할 수 없는 워크플로는 실행하지 마세요.](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners)
- 실행 중 약 1분마다 GitHub CLI로 비공개 상태와 사용하도록 설정한 러너의 등록을 다시 확인합니다. 권한이나 네트워크 문제로 확인에 실패하면 새 러너를 시작하지 않고 기존 작업 종료를 기다립니다. 로그인과 네트워크가 복구되면 다시 확인합니다. 수동 일시정지는 직접 **다시 시작**을 눌러야 풀립니다.

- GitHub가 종료 중인 러너에 새 작업을 배정하면 시작 훅이 워크플로 실행을 차단할 수 있습니다. Actions 로그를 확인하고 러너가 준비된 뒤 해당 작업을 다시 실행하세요.

**전환**하려면 일시정지하고 러너 종료를 확인하세요. **러너 운영 방식 → 연결 변경**에서 자동 분산으로 바꿉니다. 자동 분산에서는 **저장소 → 운영 방식 및 저장소 변경**에서 고정 모드로 돌아갈 수 있습니다. 워크플로의 `runs-on`도 확인하세요. 등록과 기존 앱 권한은 유지되며, 두 방식이 동시에 실행되지는 않습니다.

**삭제 또는 복구**하려면 **러너 운영 방식 → GitHub에서 러너 보기**에서 이 Mac의 러너 이름을 대조하세요. 수를 줄였다면 `work/fixed/`의 해당 저장소와 실행 환경 기록도 확인하세요. 보관한 러너 이름은 `mr-fixed-` 뒤에 기록의 `key` 값을 붙인 형태입니다. 러너를 중지한 상태에서 [GitHub 등록을 해제](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners)합니다. 영구 삭제하려면 선택했던 실행 환경의 Docker 볼륨 중 각 이름과 정확히 일치하는 인증 볼륨만 별도로 삭제하세요. 볼륨을 잃었다면 GitHub에서 해당 이름을 제거하고 같은 저장소와 실행 환경을 다시 확인하세요. 남은 정상 등록은 재사용합니다. 저장소를 공개로 바꾸기 전에 반드시 이 절차를 마치세요.

### 여러 저장소 공유

고정 러너에서 한 가지 등록 방식을 선택하세요. 아래 명령은 각각 독립적인 예입니다. CI 작업에서는 공통으로 [`runs-on: self-hosted`](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/use-in-a-workflow)를 사용합니다.

```sh
# 저장소마다 2개씩 총 6개 등록, Mac에서 동시에 최대 2개 실행
minirunner connect --fixed acme/web,acme/api,acme/mobile --count 2

# 기존 조직 그룹에 2개 등록, 허용된 저장소가 같은 러너를 공유
minirunner connect --fixed-org acme --group MiniRunner --count 2
```

- **저장소별 등록**에는 각 비공개 저장소의 관리 권한과 Actions 읽기 권한이 필요합니다. MiniRunner는 한 번에 한 저장소씩 대기 중이거나 진행 중인 워크플로의 작업을 확인합니다. Linux와 현재 CPU에 맞는 `self-hosted` 작업만 집계합니다. 요청량에 따라 확인 간격이 늘어나며 60초가 지난 결과를 근거로 자리를 옮기지 않습니다. 새 러너가 연결되는 동안이나 작업 결과를 전송할 때는 자리를 유지합니다. 등록과 인증 볼륨은 저장소 사이에 옮기지 않습니다.
- **조직 러너 그룹**은 GitHub의 **조직 → Settings → Actions → Runner groups**에서 미리 준비하세요. 이 조직에서 관리하는 **Selected repositories** 그룹에 신뢰하는 비공개 저장소만 추가하고 공개 저장소 접근은 끄세요. 필요하면 `gh auth refresh -h github.com -s admin:org`로 권한을 추가하세요. 그룹에 워크플로 제한이 있으면 실행할 워크플로가 허용됐는지도 확인하세요. [그룹 정책과 접근 관리](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/manage-access)
- **변경**할 때는 일시정지하고 모든 작업이 끝난 뒤 **러너 운영 방식 → 연결 변경**을 누르세요. 조직 그룹의 저장소는 GitHub에서 먼저 변경합니다. 앱은 검토한 목록과 ID를 저장하고 등록 직전과 직후, 실행 중 약 1분마다 다시 확인합니다. 작업 시작 시에도 저장소 이름과 ID를 확인합니다. 그룹에서 제외된 러너나 공개로 바뀐 저장소가 발견되면 새 작업 수락을 중단합니다. 같은 이름으로 다시 만든 저장소도 새로 승인해야 합니다.
- **복구**할 때는 등록 범위를 확인하세요. 저장소는 `<저장소 ID>-<실행 환경>.json`, 조직은 `org-<조직 ID>-<그룹 ID>-<실행 환경>.json`을 `work/fixed/`에 사용합니다. 비활성 등록은 GitHub가 [오래된 오프라인 러너를 삭제](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners)할 수 있습니다. 이때 연결 변경 화면에서 등록을 다시 확인하세요.
- **보안**상 그룹 안에서는 같은 러너의 작업 파일과 캐시를 다른 저장소가 사용할 수 있습니다. 실행 코드의 신뢰 범위가 다르면 별도 환경에서 격리하세요. [GitHub 보안 안내](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners)

### 맥미니에서 Docker 연결 확인

**일시적으로 끊기면 기다리세요.** MiniRunner 감독 프로세스가 실행 중이면 저장한 Docker 엔진을 주기적으로 확인합니다. 연결이 끊긴 동안 새 Linux 러너 등록을 보류하고 기존 러너 정보를 보존합니다. Docker가 응답하면 컨테이너를 다시 확인하고 필요한 러너를 실행합니다. 수동 일시정지는 유지됩니다. 이미 실패한 GitHub 작업은 별도로 다시 실행하세요.

![개요에서 OrbStack 재연결 상태와 열기 및 재시작 명령 복사 버튼을 보여 주는 화면](screenshots/overview-retry-ko.png)

1. **엔진을 껐다면** 개요에서 해당 환경의 시작 또는 열기 버튼을 누르세요. 터미널에서는 `colima start --activate=false` 또는 [`orb start`](https://docs.orbstack.dev/headless)를 사용합니다.
2. **계속 연결되지 않으면** 러너 계정에서 `docker context ls`와 위 표의 연결 확인 명령을 실행하세요. Colima에 `already running`이 떠도 가상 머신이 멈췄을 수 있습니다.
3. **재시작은 마지막에** 하세요. 그 엔진의 다른 컨테이너도 중단됩니다. 다른 작업이 끝난 뒤 **재시작 명령 복사**를 눌러 터미널에서 실행하세요. Colima는 `colima stop && colima start --activate=false && docker --context colima info`, OrbStack은 `orb restart docker && docker --context orbstack info`입니다. MiniRunner는 이 명령을 자동으로 실행하지 않습니다. 프로필이나 볼륨을 지울 필요가 없습니다.
4. **Docker가 정상인데도 대기한다면** `minirunner status`로 일시정지와 디스크 여유 공간을 확인하세요. `disk_hard_floor_gb`(기본 12GB) 아래에서는 새 작업이 보류됩니다.

**Mac에 직접 설치한 Actions 러너**는 별도로 관리합니다. Linux 러너에는 Mac의 Docker 소켓을 마운트하지 않습니다. CI에서 `docker`나 `docker compose`를 직접 실행하려면 Docker에 접근할 수 있는 러너의 실제 라벨을 지정하세요. 예를 들어 기본 라벨이 있는 Apple Silicon Mac에는 `runs-on: [self-hosted, macOS, ARM64]`를 쓸 수 있습니다. 해당 작업만 OrbStack을 쓰게 하려면 그 Mac에서 연결을 확인한 뒤 작업 환경 변수에 `DOCKER_CONTEXT: orbstack`을 지정하세요. MiniRunner에서 실행 환경을 변경해도 별도로 등록한 러너는 이동하지 않습니다.

## 자동 분산 관리

자동 분산의 간편 연결은 개인 또는 조직이 소유한 비공개 GitHub 앱을 만듭니다. 공유 앱으로 로그인한 Mac을 옮길 때는 [전환 및 권한 해제 절차](getting-started.ko.md#기존-연결-바꾸기)를 따르세요. GitHub에서 승인한 범위와 별도로, 비공개 앱의 실행 토큰은 확인한 저장소와 선택한 기능의 권한으로 제한합니다. GitHub에서 저장소를 제거한 뒤 토큰 발급에 실패하면 저장소 목록을 다시 확인하고 저장하세요.

연결을 변경하려면 일시정지하고 작업이 끝날 때까지 기다리세요. **저장소 → 운영 방식 및 저장소 변경**에서 실행 환경을 확인한 뒤 **GitHub에서 저장소 관리**를 눌러 선택을 변경하세요. 돌아와 **선택한 저장소 확인**을 누르고 전체 목록을 검토한 뒤 저장합니다. 이전 버전에서 연결했다면 **저장된 앱**에서 소유자 유형과 정확한 목록을 확인하세요. **앱 가져오기**에서는 로컬 PEM 파일을 선택합니다. 키나 토큰을 TOML에 입력하지 마세요. [권한 및 복구 안내](organization-approval.md)

기존 설정은 `repositories`가 없거나 비어 있으면 단일 대상과 유휴 워커 방식을 유지합니다. **Pause** 후 작업이 끝나면 저장소 설정을 다시 저장하거나 아래 항목을 기존 섹션에 병합하세요. 기존 App ID와 설치 ID는 유지하세요. 로컬 배정은 상태 변수 없이 동작합니다. slim 배정에는 상태 게시가 필요합니다.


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

여러 저장소는 동일 소유자의 Linux 모드에서 지원하며 첫 저장소가 `target`입니다. 각 가중치는 1~10, 기본 1입니다. 두 저장소에 계속 작업이 있으면 2 대 1 가중치는 장기적으로 약 2 대 1의 등록 기회를 줍니다. 실행 시간 비율과 순서를 보장하지 않습니다. 대기열과 배정 이력은 프로세스를 재시작하면 초기화됩니다.

한 주기에 저장소 하나를 순환 조회합니다. 기본 10초 간격에 API 및 처리 시간이 더해집니다. 각 조회는 대기·진행 중인 워크플로를 상태별 최대 100개, 그중 실행 8개와 실행당 작업 300개까지 확인합니다. 대규모 대기열은 늦게 감지되거나 누락될 수 있습니다. 로컬 라벨이 포함되고 모든 요구 라벨이 호환되는 작업만 대상으로 합니다. 등록 후 120초가 지난 유휴 러너는 정리합니다.

`~/Library/Application Support/MiniRunner/work/usage.sqlite3`는 저장소, 워커 ID와 분 단위로 올림한 실행 시간을 기록합니다. 종료된 작업에는 실패한 작업도 포함되며, 예상 가치는 무료 크레딧을 반영한 실제 절감액과 다릅니다. 재시작 복구는 기존 `fleet.json`을 사용합니다.

**고정 러너**는 일시정지 후 모든 러너가 종료되면 **러너 운영 방식 → 실행 환경 변경**에서 새 엔진을 선택하고 저장소나 그룹을 다시 확인하세요. 엔진마다 등록과 Docker 볼륨이 분리됩니다. 이전 등록은 오프라인으로 남습니다. 고정 러너는 TOML 값만 바꾸거나 인증 볼륨을 복사하지 마세요.

**자동 분산**은 일시정지하고 작업이 끝나면 **저장소 → 운영 방식 및 저장소 변경**에서 변경하세요. 수동으로 설정할 때는 앱과 감독 프로세스를 종료하고 `~/.config/minirunner/config.toml`의 기존 섹션을 수정합니다. 선택한 실행 환경을 먼저 시작한 뒤 앱을 여세요.

```toml
[runners]
linux_runtime = "colima" # colima | orbstack | docker
os_mode = "linux" # linux | macos | both
max_concurrent = 2
container_memory_gb = 6
min_idle = 1
max_idle = 2
```

이 설정은 컨테이너에 최대 12GB를 할당합니다. 여유 메모리가 부족하면 동시 실행 수나 워커당 메모리를 줄이세요. 주문형 모드에서는 min_idle과 max_idle을 사용하지 않습니다. 공유 캐시는 `~/Library/Application Support/MiniRunner/cache`에 저장됩니다.

## 감독 프로세스

메뉴 막대 앱이 별도 Rust 감독 프로세스를 시작합니다. 앱을 종료해도 계속 실행됩니다. 아래에서 상태 확인, 작업 완료 후 종료, 포그라운드 시작 중 필요한 명령을 선택하세요.

```sh
./target/release/minirunner status
./target/release/minirunner stop
./target/release/minirunner start
```

로그인 시 자동 실행하려면 응용 프로그램 폴더에 앱을 설치하고 [LaunchAgent 파일](../resources/com.minirunner.app.plist)을 `~/Library/LaunchAgents/`에 복사한 뒤 다시 로그인하세요. KeepAlive 설정으로 앱이 종료되면 자동으로 다시 열립니다.

### 재부팅 후에는 언제 시작되나요?

이 Mac에 **처음 로그인하면** 사용자의 LaunchAgent와 로그인 항목이 시작됩니다. [FileVault가 켜져 있으면 자동 로그인을 사용할 수 없습니다.](https://support.apple.com/ko-kr/102316) 로그인 후 화면을 잠가도 작업은 계속됩니다.

- **별도로 등록한 macOS 러너**는 러너 폴더에서 `./svc.sh status`로 로그인 서비스 등록과 실행 상태를 확인하세요.
- **OrbStack에서 별도로 실행한 고정 Linux 러너**는 `orbctl config get app.start_at_login`이 `true`여야 로그인할 때 OrbStack과 함께 시작할 수 있습니다. 컨테이너의 [재시작 정책](https://docs.docker.com/engine/containers/start-containers-automatically/)이 `unless-stopped`이면 직접 중지한 컨테이너는 그대로 멈춰 있습니다.
- **정리만 자동 실행**하려면 `minirunner cleanup --background on`을 한 번 실행하세요. `minirunner cleanup --dry-run`으로 정리 설정을, `launchctl print "gui/$(id -u)/com.minirunner.cleanup"`으로 실행 상태를 확인하세요. 별도 러너와 정리만 사용할 때는 메뉴 막대 앱을 로그인 항목에 추가할 필요가 없습니다.

## 디스크 자동 정리

**캐시 → 설정**에서 여유 공간 기준을 바꾸고 프로젝트 경로, macOS 러너 설치 경로 또는 CI 캐시 이름을 하나씩 입력한 뒤 **저장**하세요. Xcode 색인과 중간 빌드 파일은 별도로 켤 수 있습니다. **목록에서 제외**하고 저장하면 해당 폴더의 파일은 그대로 남습니다. **캐시 → 끄기**로 자동 삭제를 멈출 수 있습니다.

![여유 공간, 자동 정리 기준, 등록한 폴더를 보여 주는 캐시 화면 예시](screenshots/cache-ko.png)

1. 감독 프로세스는 보통 1분마다 MiniRunner 전용 캐시를 확인합니다. 기본 한도는 30 GiB, 보관 기간은 14일입니다. 사용 중인 캐시는 보호합니다.
2. 여유 공간이 설정값보다 적으면 전용 캐시를 먼저 정리합니다. 새 설치의 기준은 30 GiB(약 32.2 GB)이며 기존 설정값은 유지합니다. 그래도 부족할 때만 등록한 폴더 안에서 24시간 이상 수정되지 않은 항목을 오래된 순서로 지웁니다. 항목마다 실제 여유 공간을 다시 확인합니다.
3. 실행 중인 작업이나 빌드, 열린 파일, 잠금 표시(`.minirunner-active`), 심볼릭 링크를 확인합니다. 안전하게 정리할 수 있는 항목이 없으면 멈춥니다. 여유 공간이 기본 12 GiB 미만이면 자동 정리를 꺼도 MiniRunner가 새 작업을 제한합니다.

| 등록 예시 | 자동 정리 대상 |
|---|---|
| Rust 프로젝트 `~/dev/app` | Cargo가 만든 `target/debug/build`, `target/debug/incremental` |
| Flutter 프로젝트 `~/dev/mobile` | `build/test_cache`, `build/app/intermediates`, `.dart_tool/flutter_build` |
| Next.js 앱 `~/dev/site` | `package.json`에 `next`가 선언되어 있고 빌드 흔적이 있는 `.next`. 모노레포의 앱은 각각 등록합니다. |
| Xcode 선택 | `DerivedData`의 모듈 캐시, 색인, `Build/Intermediates.noindex`. 배포본, 시뮬레이터, Swift 패키지 소스는 유지합니다. |
| macOS 러너 `~/actions-runner` | 기본 `_work/저장소/저장소`에서 체크아웃과 파일 변경 후 7일이 지난 `.next` 및 pnpm이 설치한 `node_modules` |
| CI 캐시 이름 `web-ci` | `~/Library/Caches/web-ci` 안의 `next/pr-번호/64자리해시`, `pnpm-store/v번호` |

추가 대상은 직접 등록한 경우에만 검사합니다. 러너는 등록 파일 `.runner`가 있는 설치 폴더를 지정하세요. `_work` 전체나 `_tool`, 일반 개발 프로젝트의 `node_modules`, Docker 이미지와 볼륨은 유지합니다. Git 저장소의 `.next`, `.dart_tool/flutter_build`, 러너 의존성은 Git에서 무시하고 추적 파일이 없을 때만 정리합니다. 내부 의존성 링크의 대상은 따라가지 않습니다. 빌드 경로에는 다시 만들 수 있는 파일만 두세요. 다음 빌드는 의존성 설치와 재빌드로 길어질 수 있습니다.

별도 GitHub 러너를 사용하는 Mac에서는 다음처럼 로그인할 때 **로컬 정리만** 실행할 수 있습니다. GitHub 연결, 키체인, Docker 없이 동작합니다. 감독 프로세스가 실행되면 정리를 그쪽에 맡깁니다.

```sh
export PATH="/Applications/MiniRunner.app/Contents/MacOS:$PATH"
minirunner cleanup --add-project ~/dev/app  # 실제 프로젝트 경로로 변경
minirunner cleanup --add-ci web-ci          # 실제 CI 캐시 이름으로 변경
minirunner cleanup --add-runner ~/actions-runner
minirunner cleanup --xcode on
minirunner cleanup --threshold 50           # 여유 공간 50 GiB를 목표로 설정
minirunner cleanup                        # 등록한 폴더의 정리 대상 미리 보기
minirunner cleanup --background on          # 로그인 시 정리 전용 프로세스 시작
```

`minirunner cleanup --apply`는 같은 조건으로 등록한 폴더를 한 번 검사하고 정리합니다. `--remove-runner ~/actions-runner`와 `--xcode off`로 해당 범위만 제외할 수 있습니다. `--disable`과 `--enable`은 전용 캐시와 등록한 폴더의 자동 정리를 함께 제어합니다. 앱을 지우기 전에는 `minirunner cleanup --background off`로 정리 전용 로그인 항목을 제거하세요. `minirunner stop`은 러너 감독 프로세스만 종료합니다.

## 무료 러너 풀

이미 조직용 앱이 있다면 [기기 로그인과 등록 방법](quick-connect.ko.md)을 참고하세요. `minirunner team --org acme`는 권한을 미리 채운 등록 링크를 인쇄합니다. [오프라인 전환](../cloudflare/standby/README.md)은 별도 배포 후 `minirunner standby on`으로 신호 게시를 활성화하는 선택 기능입니다. `minirunner standby config`는 인증 정보가 없는 Worker 설정을 출력합니다. 연결을 해제하기 전에는 Cron Trigger를 끄고 `minirunner standby off`로 신호를 중지하세요.

[한 줄로 연결하기](getting-started.ko.md#무료-러너-풀) · [전체 예제](../examples/free-pool.yml) · [조직 권한 검토](organization-approval.md#free-runner-pool-review)

1. **처음 연결할 때** 조직의 비공개 저장소를 대상으로 **무료 러너 풀**을 고르거나 `minirunner connect --org acme --pool`을 실행하세요. 조직 앱에 저장소 Variables 읽기·쓰기와 조직 Administration 읽기를 추가로 승인합니다. 개인 풀은 `minirunner connect --pool`로 연결하며 자체 호스팅 전용입니다. 같은 저장소를 관리하는 Mac은 한 대만 두세요.
2. 사용할 서비스에 조직 전체의 지출 차단을 설정하세요. [GitHub Actions 제품 예산](https://docs.github.com/en/billing/how-tos/set-up-budgets)과 [Blacksmith GitHub Actions 사용 한도](https://docs.blacksmith.sh/blacksmith-administration/spend-limits) 모두 $0에 추가 사용 차단을 설정해야 해당 서비스가 후보에 들어갑니다. 조직이 이 설정을 지원하지 않으면 그 서비스는 건너뜁니다. Blacksmith는 저장소에 앱을 설치하고 [CLI](https://docs.blacksmith.sh/blacksmith-cli/overview)에서 `blacksmith auth login`을 실행하세요. MiniRunner는 같은 사용자의 `~/.local/bin`, `/usr/local/bin`, `/opt/homebrew/bin`에서 `blacksmith`를 찾습니다.
3. **러너 우선순위**나 `minirunner status`에서 마지막 게시 결과를 확인하고 `minirunner init --pool --print`로 예제를 검토하세요. 조직에서는 `runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}`로 새 실행을 시작합니다. 기존 Auto의 `route` 작업과 관련 의존성은 더 이상 쓰는 곳이 없으면 정리하세요. 연결만으로 워크플로 파일이 바뀌지는 않습니다.

**선택 기준** · 초기 설정에서는 Mac과 컨테이너 가상 머신 중 작은 쪽의 가용 메모리에서 1GB를 남기고, 작업당 3GB 이상이면 두 자리를 추천합니다. 그보다 적으면 한 자리를 추천합니다. 실제 빈자리는 시작 중이거나 실행 중인 러너, CPU, 메모리와 디스크 상태를 반영합니다. 빈자리가 없으면 GitHub, Blacksmith 순으로 시도합니다. 한 서비스에서 대기 또는 실행 중인 작업이 관측되면 그 서비스는 일단 건너뜁니다. 연결 저장소를 순환하며 조사하므로 저장소가 많거나 API가 느릴 때 모든 대기열이 60초 안에 확인되지 않으면 자체 호스팅으로 돌아갑니다. 동시에 시작한 작업은 같은 변수를 읽을 수 있습니다. 작업별 예약이나 이미 대기 중인 작업의 이동은 지원하지 않습니다.

**한도 확인** · 약 60초마다 각 서비스를 독립적으로 확인합니다. 120초 경과, UTC 월 변경, 조회 실패 시 해당 서비스를 제외합니다. GitHub는 [조직 예산](https://docs.github.com/en/rest/billing/budgets#get-all-budgets-for-an-organization)과 [소유자 전체 사용량](https://docs.github.com/en/rest/billing/usage)을 읽고 순 청구액이 0인지 봅니다. [Free 기준 $12](https://docs.github.com/en/billing/reference/product-usage-included)에서 이번 달 Actions 및 클라우드 샌드박스 할인 전 금액을 뺀 뒤 [표준 Linux 분당 $0.006](https://docs.github.com/en/billing/reference/actions-runner-pricing)로 361분을 더 감당할 수 있을 때만 사용합니다. 더 큰 요금제에서도 같은 기준을 사용합니다. Blacksmith는 `blacksmith usage limits --group runners --format json --org acme` 결과에서 해당 조직의 지출액 0과 새 작업 허용을 확인합니다. 사용량 집계 지연, 동시 시작, 다른 프로젝트의 사용량 때문에 제공사가 작업을 차단할 수 있습니다. 이 확인은 러너 외 서비스 요금을 포함한 청구액을 보장하지 않습니다.

**연결 해제** · 일시정지하고 작업이 끝나면 모든 대상의 **Settings → Secrets and variables → Actions → Variables**에서 `MINIRUNNER`가 `self-hosted`인지 확인합니다. CI를 로컬 전용 라벨로 되돌리고 배정 방식을 변경한 다음 불필요한 변수와 권한을 정리합니다. 감독 프로세스는 정상 종료와 연결 변경 때 자체 호스팅으로 복구를 시도합니다. 앱 창만 닫으면 감독 프로세스는 계속 실행됩니다. GitHub 변수는 자동 만료되지 않으므로 절전, 비정상 종료나 권한 손실 뒤에는 남은 값을 확인하세요. 필요하면 직접 `self-hosted`로 바꾸세요.

## GitHub 자동 배정

이 Mac의 Linux 컨테이너(기본 ARM64)와 GitHub 호스팅 러너(x64)에서 모두 실행할 수 있는 작업에 사용하세요. 빌드 도구와 내려받는 바이너리가 두 아키텍처를 지원하는지 확인하세요. 전용 GitHub 앱 또는 PAT에 선택한 비공개 저장소별 Variables 읽기·쓰기 권한이 필요합니다. Linux 저장소 풀을 사용하고 `[router]`에 `github_auto = true`, `enabled = false`를 설정합니다. 공개 서버, Cloudflare 계정, 공유 장부, 결제 조회 토큰은 필요 없습니다.

1. 처음 연결할 때 **GitHub 자동 배정**을 선택하거나 터미널에서 `minirunner connect --auto`를 실행하세요. 조직은 `--org acme`를 추가합니다. 소유자, 권한, 선택한 저장소를 확인하고 저장하세요. CLI는 감독 프로세스를 포그라운드로 실행합니다. 다음부터는 `minirunner connect`로 저장한 설정을 사용하세요.
2. 저장된 연결을 변경하려면 일시정지 후 작업이 끝날 때까지 기다리세요. **러너 우선순위 → GitHub 자동 배정 설정 → GitHub 앱 설정 열기**로 이동해 앱 권한을 **Variables → Read and write**로 변경한 뒤 설치된 앱의 새 권한을 승인하세요. MiniRunner에서 권한을 다시 확인하고 저장한 뒤 실행을 재개하세요. 개요 또는 `minirunner status`에서 여유 슬롯 게시에 성공했는지 확인합니다.
3. **워크플로 → 첫 실행**에서 파일을 복사하고 GitHub 편집기를 여세요. 필요하면 복사한 YAML을 붙여 넣습니다. 내용을 검토한 뒤 신뢰하는 비공개 저장소에 `.github/workflows/minirunner.yml`로 커밋하세요. 파일이 바뀌면 테스트가 실행됩니다. 기본 브랜치에 병합한 뒤에는 **Actions → MiniRunner check → Run workflow**에서 직접 1~256개 작업을 실행할 수 있습니다. 테스트는 저장소 코드를 내려받지 않고 러너 정보만 출력합니다.
4. 기존 CI에는 같은 저장소의 `.github/workflows/`에 [choose-runner.yml](../.github/workflows/choose-runner.yml)을 저장하세요. 라벨을 바꿨다면 앱이나 CLI에서 파일을 생성하세요. [단일 작업](../examples/github-auto.yml) 또는 [병렬 작업](../examples/github-auto-matrix.yml) 예제를 참고해 기존 작업의 `needs`에 `route`를 추가합니다. 병렬 작업은 `job_count`를 한 번 전달하고 `fromJSON(needs.route.outputs.matrix)`로 행렬을 읽어 `runs-on`에 `matrix.runner`를 사용하세요. 0부터 시작하는 `matrix.shard`로 테스트를 나누고 배포는 행렬 밖에 두세요.

별도 터미널에서 대상 저장소로 이동하거나 경로를 지정해 `minirunner init [--local | --pool | --auto | --router] [--print] [directory]`를 실행하세요. 기본 테스트 파일은 저장된 배정 방식을 따릅니다. 옵션은 생성할 파일에만 적용됩니다. `--print`로 저장 전 내용을 확인하고 `--router`로 기존 CI용 배정 파일을 만드세요. 워크플로 경로의 심볼릭 링크는 거부하며 기존 파일을 덮어쓰거나 커밋하거나 푸시하지 않습니다.

**작업 배정 원리**

- MiniRunner는 저장소가 여전히 비공개인지 확인한 뒤 각 저장소의 Actions 변수 `MINIRUNNER_CAPACITY`에 `version`(1), `mac_label`, `updated_at`(유닉스 초), `free_slots`, `offline`만 기록합니다. 변경은 감독 프로세스가 감지한 주기에 게시하며 값이 같으면 30초 간격을 목표로 갱신합니다. 폴링 주기와 API 처리 시간에 따라 늦어질 수 있습니다.
- `ubuntu-slim`에서 실행한 배정 작업이 해당 워크플로에 전달된 변수 값을 읽습니다. 작업 5개에 여유 슬롯 2개라면 Mac에 2개, `ubuntu-latest`에 3개를 배정합니다. 여유 슬롯이 없거나 오프라인으로 표시되거나 정보가 90초보다 오래되면 전부 GitHub에서 실행합니다. 동시에 시작된 워크플로는 같은 여유 슬롯을 볼 수 있습니다. Mac은 실행 한도를 유지하므로 초과분은 대기합니다. [배정이 끝난 작업은 라벨을 유지합니다](https://docs.github.com/en/actions/reference/runners/self-hosted-runners).
- 변수가 없거나 형식이 잘못됐거나 라벨이 다르면 배정을 중단합니다. 개요의 게시 상태, 저장소의 **Settings → Secrets and variables → Actions → Variables**, 앱 권한을 확인하세요. 필요하면 배정 파일의 라벨을 갱신한 뒤 새로 실행하세요.
- Mac이 일시정지된 동안에도 배정과 호스팅 빌드에 [요금이 발생할 수 있습니다](https://docs.github.com/en/billing/concepts/product-billing/github-actions). 자동 배정에는 자체 지출 한도가 없습니다. GitHub Actions 예산을 설정하거나 **이 Mac만**을 사용하세요.

**자동 배정을 끌 때**는 먼저 호출하는 워크플로를 로컬 라벨로 바꾸세요. 자동 배정 행렬 의존성과 사용하지 않는 `route` 작업을 제거합니다. 자동 배정 테스트 파일도 삭제하거나 `minirunner init --local --print`의 출력으로 교체하세요. 이전 실행이 끝나면 MiniRunner에서 **이 Mac만**을 선택하고 불필요한 Variables 권한을 제거한 뒤 저장소를 다시 확인하세요. 사용하지 않는 저장소 변수도 지우세요. 게시만 중단하면 정보가 만료된 뒤 기존 자동 배정 워크플로가 GitHub에서 실행됩니다.

## 라우팅

여러 저장소의 예약, 사용량 확인, Blacksmith가 필요하면 **러너 우선순위 → 고급**에서 [하이브리드 호출 예제](../examples/hybrid.yml)를 검토하세요. 이 방식을 켜기 전에 GitHub 자동 배정을 끄세요.

[기본 예제](../examples/ci-workflow.yml)는 로컬 러너를 기다립니다. 기본 10초마다 여유 메모리에서 1GB를 남기고 워커당 메모리로 나눠 상한을 계산합니다. CPU 사용률이 기본 임계값 80%에 가까워지면 한도를 단계적으로 낮춥니다. 높은 부하가 3회 연속이면 새 작업을 중단하고 3회 연속 정상일 때 재개합니다. 실행 중인 작업 수는 일시적으로 한도보다 클 수 있습니다.

[배정 작업](../.github/workflows/route.yml)은 `ubuntu-slim` 한 곳에서 끝납니다. 개인 저장소와 조직 러너 모두 지원합니다. 조직 공용 러너를 쓰려면 **PAT**에서 조직명만 입력하고 조직 자체 호스팅 러너 관리 권한을 부여하세요. 조직 소유 저장소를 개별 등록하려면 `org/web, org/api`로 입력하세요.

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

**동시 한도와 대기열**

- 앱과 [공통 워크플로](../.github/workflows/route.yml) 또는 [단일 파일](../examples/router-workflow.yml)을 함께 갱신하세요. 이전 YAML은 한도와 오프라인 설정을 적용하지 않습니다. 같은 소유자의 모든 호출자가 같은 장부와 정책을 사용해야 합니다.
- `github_max_concurrent`와 `blacksmith_max_concurrent`는 각각 0~256입니다. 생략하면 예산만 적용하고 0이면 새 배정을 막습니다. 대기열에서 확인한 실행·대기 작업과 최근 120초의 배정 예약을 차감합니다. 예약과 활성 작업이 겹치면 일찍 대기할 수 있습니다. 월간 예산 예약은 별도로 유지합니다.
- 연결한 개별 저장소의 인식 가능한 호스팅 라벨과 `blacksmith-` 라벨만 집계합니다. `ubuntu-slim` 배정 작업은 제외합니다. 공급자 계정 전체의 실제 유휴 러너 수는 알 수 없습니다. 조직 공용 그룹, 불완전한 조회, 저장소당 실행 8개 초과, 조회 실패 또는 가장 오래된 조회가 60초를 넘긴 경우 한도를 설정한 공급자에 새로 배정하지 않습니다. 저장소 수와 폴링 주기에 따라 모든 저장소를 60초 안에 조회하기 어려울 수 있습니다.
- `retry_seconds`는 기본 0초, 최대 15초입니다. 모든 조각의 자리가 확보되지 않으면 한 번에 예약할 수 있을 때까지 기다립니다. slim은 Variables 읽기 권한이 있을 때 약 3초마다 최신 상태를 확인합니다. 생존 확인을 포함해 실행 시작 후 33초 안에 재확인을 마칩니다. 시간이 끝나면 확보한 만큼 배정하고 나머지는 Mac에서 대기합니다. 배정이 끝나면 `runs-on`을 바꾸지 않습니다.
- 개요와 CLI에서 최근 실행·대기 수를 확인합니다. 개요의 예약 수는 로컬 SQLite 장부를 쓸 때만 표시됩니다. 공유 장부 모드에서는 `reservations.json`의 만료되지 않은 `holds`에서 Mac의 `count`, GitHub의 `github`, Blacksmith의 `external`을 확인합니다.

**공유 장부 설정**

1. **러너 우선순위 → 고급**에서 **하이브리드 배정**과 **slim 배정용 상태 게시**를 켭니다. Mac에 Variables 쓰기 권한을 부여하고 `MINIRUNNER_STATE`가 게시됐는지 확인합니다. Free 조직의 비공개 저장소는 개별 등록해 저장소 변수를 사용하세요.
2. 소유자마다 비공개 `OWNER/minirunner-ledger` 저장소 하나를 준비합니다. 기본 브랜치 루트에 `reservations.json`을 아래 형식으로 한 번만 초기화합니다. 월은 UTC 기준으로 자동 이월합니다. 이전 장부에서 전환할 때는 진행 중인 예약을 정산하고 모든 저장소를 함께 전환하세요.
3. 호출 저장소의 Actions 시크릿 `MINIRUNNER_LEDGER_TOKEN`에는 장부 저장소에만 Contents 읽기·쓰기가 가능한 토큰을 지정합니다. `MINIRUNNER_BILLING_TOKEN`에는 아래 사용량 읽기 권한과 상태가 게시되는 저장소 또는 조직의 Variables 읽기 권한을 부여합니다. 신뢰할 수 있는 워크플로만 이 시크릿을 사용하도록 제한하세요.

```json
{"version":1,"month":"2000-01","github":0,"external":0,"holds":[]}
```

Slim은 Mac 슬롯을 120초, GitHub와 Blacksmith 예약을 UTC 월말까지 보관합니다. 예약마다 장부 파일의 이전 SHA를 조건으로 커밋합니다. 충돌하면 최대 4회까지 읽기와 계산을 다시 시도합니다. 파일 누락, 손상, 쓰기 실패 또는 응답 유실 시 외부 배정을 하지 않습니다. 취소하거나 일찍 끝난 작업도 예약을 반환하지 않습니다. GitHub 보고액과 예약을 모두 차감하므로 실제 잔액보다 일찍 중지할 수 있습니다. [Blacksmith](https://www.blacksmith.sh/pricing)는 켜진 경우에만 31분당 $0.124로 계산합니다.

[오프라인 전환](../examples/offline-fallback.yml)은 `MINIRUNNER_OFFLINE_FALLBACK=true`로 켭니다. 슬롯이 없으면 즉시 다음 공급자를 확인합니다. 여유 슬롯이 있으면 배정 시작 이후의 새 상태를 최대 24초간 확인합니다. Mac은 여유가 있을 때 10초마다 게시를 시도하므로 폴링 간격과 여러 저장소의 API 사용량을 확인하세요. 정상 종료, 상태 만료 또는 새 응답이 없을 때 기본 후보는 GitHub입니다. 이때 동시 한도를 지정한 공급자는 새로 배정하지 않습니다. 조직 저장소의 Blacksmith는 앱의 유료 배정과 `blacksmith_offline`을 켜고 저장소에 `MINIRUNNER_OFFLINE_BLACKSMITH=true`도 설정해야 합니다. 게시 후 한 시간이 지난 정책으로는 오프라인 유료 배정을 하지 않습니다. 상태 읽기 오류나 장부 오류가 발생하면 Mac 대기열을 사용합니다. 이미 배정된 작업은 이동하지 않습니다. 게시를 중단할 때는 오프라인 전환도 끄세요.

[기존 로컬 배정](../examples/local-allocator.yml)은 상태 게시를 끄고 Mac의 SQLite 장부를 사용합니다. Mac이 바쁘거나 꺼지면 배정 자체가 대기합니다. 같은 소유자의 공유 장부 방식과 혼용하지 마세요.

MiniRunner는 2분마다 저장소 소유자 전체의 [월간 사용량 요약](https://docs.github.com/en/rest/billing/usage)을 조회합니다. 개인 계정에는 Plan 읽기, 조직에는 Administration 읽기 권한이 필요합니다. 사용량 조회 실패, 5분 경과, 월 변경, 잔액 부족 시 GitHub 호스팅을 건너뜁니다. GitHub를 켜 둔 상태에서 사용량을 확인할 수 없으면 유료 배정도 차단합니다. Blacksmith는 [조직 저장소](https://docs.blacksmith.sh/introduction/quickstart)에서 명시적으로 켠 경우에만 사용합니다.

[GitHub Free의 월 $12](https://docs.github.com/en/billing/concepts/product-billing/github-actions)에서 Actions와 클라우드 샌드박스의 할인 전 사용액과 [slim 분당 $0.002](https://docs.github.com/en/billing/reference/actions-runner-pricing) × 101분(향후 100회와 현재 1회)을 차감합니다. 남은 금액을 $0.186(표준 Linux 분당 $0.006 × 31분)으로 나눈 정수만큼만 빌드를 허용합니다. 배정 제한은 1분, 빌드 제한은 30분입니다. 배정 자체와 다른 워크플로도 잔액을 소진합니다. 보고 지연, 오프라인 동시 실행, 공유 결제로 실제 잔액은 달라질 수 있습니다. 초과 과금을 막으려면 GitHub Actions 예산에서 사용 중지를 설정하세요. 로컬 검증은 Python 3와 Node.js로 `python3 scripts/test-router.py`를 실행하세요.

## 운영 시 주의할 점

- 일회용 러너의 조직 모드는 공개 저장소를 차단하고 `visibility: private`을 설정한 기본 [러너 그룹](https://docs.github.com/en/rest/actions/self-hosted-runner-groups)이나 `MiniRunner` 그룹을 우선 사용합니다. GitHub Free에서는 공개 저장소를 제외해도 기본 그룹이 `all`로 표시될 수 있습니다. 이때는 GitHub에서 조직 이름과 Free 요금제가 확인되고, 조직이 직접 소유한 기본 그룹에 `allows_public_repositories: false`가 명시된 경우에만 허용합니다. 요금제를 확인할 수 없으면 이 예외를 적용하지 않습니다.
- 러너 관리 전용 토큰에는 GitHub가 [조직 요금제](https://docs.github.com/en/rest/orgs/orgs#get-an-organization)를 반환하지 않을 수 있습니다. 기존 GitHub CLI 로그인으로 요금제를 확인할 수 있다면 `[github]`에 `verify_free_plan_with_gh = true`를 설정하세요. 기본값은 `false`입니다. API가 요금제를 생략했을 때만 `gh`에서 조직 ID와 이름, 요금제를 받아 대조합니다. 두 응답의 조직 정보가 일치하고 Free 요금제임이 확인돼야 등록합니다. 일회용 러너 관리에는 키체인의 토큰을 사용합니다. 고정 러너의 등록과 접근 확인은 GitHub CLI를 사용합니다.
- 공용 그룹에서 `runs-on: self-hosted`를 쓰면 GitHub가 기존 머신을 포함해 실행 가능한 러너에 작업을 배정합니다. 운영체제가 섞여 있다면 모든 환경에서 실행되는 작업에 사용하세요. `max_concurrent`는 MiniRunner가 관리하는 러너에만 적용됩니다. 대기 러너가 작업을 받으면 한도 안에서 새 러너를 준비하며, 작업이 끝나면 설정한 대기 수로 돌아갑니다.
- 대상 저장소, 인증 정보, Docker 컨텍스트나 라벨을 바꾸기 전에 일시정지하고 모든 작업이 끝날 때까지 기다리세요.
- Linux는 다이제스트로 고정한 공식 러너 이미지를 사용합니다. 필요한 빌드 도구는 워크플로에서 설치하세요. 저장소 모드의 캐시는 저장소와 OS별로 분리되며, 일회용 조직 러너는 작업마다 별도의 임시 캐시를 씁니다. 고정 조직 러너는 같은 러너에서 실행하는 작업들이 캐시를 공유할 수 있습니다.
- macOS 네이티브 모드는 `~/.local/share/minirunner/actions-runner`에 압축을 푼 러너가 필요합니다. 각 워커의 실행 폴더와 HOME은 분리되지만 로그인한 사용자의 권한으로 실행됩니다. 신뢰하는 작업만 전용 계정에서 실행하세요.
- 월간 실행 비용은 GitHub가 제공한 Actions 실행 시간 항목의 할인 후 청구액입니다.

### 선택적 통합 테스트

Apple Silicon Mac에서는 기본값이 Colima입니다. OrbStack은 `MINIRUNNER_TEST_RUNTIME=orbstack`, Docker Desktop은 `MINIRUNNER_TEST_RUNTIME=docker`를 지정하세요. 테스트는 홈 아래 별도 폴더에서 실행합니다. macOS 기본 임시 경로는 가상 머신에서 보이지 않을 수 있습니다. 작업 및 캐시 폴더를 쓰기 가능 상태로 공유하세요. 동시 실행 검증은 `MINIRUNNER_TEST_JOBS=2`로 설정합니다. 첫 명령은 컨테이너 내부의 네트워크를 끄고 마운트와 훅을 검사합니다. 두 번째 명령은 네트워크가 차단된 실제 컨테이너와 가상 등록 정보로 감독 프로세스의 비정상 종료와 복구를 검사합니다. 세 번째 명령은 GitHub 통신을 차단한 컨테이너 세 개로 고정 러너의 연속 실행, 일시정지와 복구를 확인하고 1개로 줄였다가 다시 3개로 늘립니다. 네 번째 명령은 모의 GitHub 응답과 격리된 컨테이너로 조직 그룹 공유, 저장소별 전환과 권한 회수를 검증합니다. 마지막 명령은 실제 GitHub 작업을 실행합니다. 신뢰할 수 있는 전용 비공개 저장소 기본 브랜치에 [테스트 워크플로](../examples/smoke.yml)를 `.github/workflows/smoke.yml`로 저장하세요. GitHub CLI 계정에는 러너 관리와 워크플로 실행 권한이 필요합니다. 테스트는 빈 대기열에서 시작해 작업을 요청하고 작업 중 감독 루프를 다시 시작해 복구와 정리를 확인합니다.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
cargo test -p minirunner-core --lib docker_recovers_after_supervisor_exit -- --ignored
cargo test -p minirunner-core --lib docker_fixed_runners -- --ignored
cargo test -p minirunner-core --lib docker_shared_group -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
