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

설치 파일은 `target/aarch64-apple-darwin/release/MiniRunner-arm64.dmg`입니다. 기본값은 임시 서명입니다. Developer ID로 서명하려면 `APPLE_SIGNING_IDENTITY`를 설정하세요. [릴리스 워크플로](../.github/workflows/release-macos.yml)에는 Base64로 인코딩한 P12 인증서와 암호를 각각 `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`로 추가합니다. 풀 리퀘스트 빌드는 임시 서명을 사용합니다. 기존 DMG를 보존하려면 `MINIRUNNER_DMG_PATH`에 다른 출력 경로를 지정하세요.

**Apple 공증은 별도 실행입니다.** 기본 빌드와 CI에서는 Apple에 파일을 제출하지 않습니다. 배포 승인을 받고 Developer ID Application 서명 ID와 기존 notarytool 키체인 프로필을 준비한 경우에만 `scripts/package-macos.sh --notarize PROFILE`을 실행하세요. 이 명령은 Apple에 서명된 DMG를 제출하고 승인 후 티켓 첨부와 검증, Gatekeeper 검사 및 체크섬 검증을 수행합니다. 승인되지 않으면 기존 DMG를 교체하지 않습니다. 공증 로그의 경고도 확인하세요. [Apple 배포 전 공증 안내](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)

[scripts/capture-rune.sh](../scripts/capture-rune.sh)를 실행하면 디버그 빌드에서 예시 데이터로 README용 Rune 화면 9장을 다시 만듭니다.

## 설정

**Repositories → Open setup → 저장된 앱**에서 소유자 유형과 저장소 목록을 확인한 후 GitHub 권한을 다시 검사하세요. **앱 가져오기**에서는 PEM 파일을 선택하세요. 키나 토큰을 TOML에 입력하지 마세요. [권한 및 복구 안내](organization-approval.md)

기존 설정은 `repositories`가 없거나 비어 있으면 단일 대상과 유휴 워커 방식을 유지합니다. **Pause** 후 작업이 끝나면 저장소 설정을 다시 저장하거나 아래 항목을 기존 섹션에 병합하세요. 기존 App ID와 설치 ID는 유지하세요. 로컬 배정은 상태 변수 없이 동작합니다. slim 배정에는 상태 게시가 필요합니다.


```toml
[github]
scope = "repo"
target = "acme/web"
repositories = ["acme/web", "acme/api"]
weights = { "acme/web" = 2, "acme/api" = 1 }

[router]
enabled = false
```

여러 저장소는 동일 소유자의 Linux 모드에서 지원하며 첫 저장소가 `target`입니다. 각 가중치는 1~10, 기본 1입니다. 두 저장소에 계속 작업이 있으면 2 대 1 가중치는 장기적으로 약 2 대 1의 등록 기회를 줍니다. 실행 시간 비율과 순서를 보장하지 않습니다. 대기열과 배정 이력은 프로세스를 재시작하면 초기화됩니다.

한 주기에 저장소 하나를 순환 조회합니다. 기본 10초 간격에 API 및 처리 시간이 더해집니다. 각 조회는 대기·진행 중인 워크플로를 상태별 최대 100개, 그중 실행 8개와 실행당 작업 300개까지 확인합니다. 대규모 대기열은 늦게 감지되거나 누락될 수 있습니다. 로컬 라벨이 포함되고 모든 요구 라벨이 호환되는 작업만 대상으로 합니다. 등록 후 120초가 지난 유휴 러너는 정리합니다.

`~/Library/Application Support/MiniRunner/work/usage.sqlite3`는 저장소, 워커 ID와 분 단위로 올림한 실행 시간을 기록합니다. 종료된 작업에는 실패한 작업도 포함되며, 예상 가치는 무료 크레딧을 반영한 실제 절감액과 다릅니다. 재시작 복구는 기존 `fleet.json`을 사용합니다.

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

이 설정은 컨테이너에 최대 12GB를 할당합니다. 여유 메모리가 부족하면 동시 실행 수나 워커당 메모리를 줄이세요. 주문형 모드에서는 min_idle과 max_idle을 사용하지 않습니다. 공유 캐시는 `~/Library/Application Support/MiniRunner/cache`에 저장됩니다.

## 감독 프로세스

메뉴 막대 앱이 별도 Rust 감독 프로세스를 시작합니다. 앱을 종료해도 계속 실행됩니다. 아래에서 상태 확인, 작업 완료 후 종료, 포그라운드 시작 중 필요한 명령을 선택하세요.

```sh
./target/release/minirunner status
./target/release/minirunner stop
./target/release/minirunner start
```

로그인 시 자동 실행하려면 응용 프로그램 폴더에 앱을 설치하고 [LaunchAgent 파일](../resources/com.minirunner.app.plist)을 `~/Library/LaunchAgents/`에 복사한 뒤 다시 로그인하세요. KeepAlive 설정으로 앱이 종료되면 자동으로 다시 열립니다.

## 라우팅

[기본 예제](../examples/ci-workflow.yml)는 로컬 러너를 기다립니다. 기본 10초마다 여유 메모리에서 1GB를 남기고 워커당 메모리로 나눠 상한을 계산합니다. CPU 사용률이 기본 임계값 80%에 가까워지면 한도를 단계적으로 낮춥니다. 높은 부하가 3회 연속이면 새 작업을 중단하고 3회 연속 정상일 때 재개합니다. 실행 중인 작업 수는 일시적으로 한도보다 클 수 있습니다.

[배정 작업](../.github/workflows/route.yml)은 `ubuntu-slim` 한 곳에서 끝납니다. 개인 저장소와 조직 러너 모두 지원합니다. 조직 공용 러너를 쓰려면 **Use PAT**에서 조직명만 입력하고 조직 자체 호스팅 러너 관리 권한을 부여하세요. 조직 소유 저장소를 개별 등록하려면 `org/web, org/api`로 입력하세요.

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

1. **Runner priority**에서 Hybrid와 **Publish state**를 켭니다. Mac에 Variables 쓰기 권한을 부여하고 `MINIRUNNER_STATE`가 게시됐는지 확인합니다. Free 조직의 비공개 저장소는 개별 등록해 저장소 변수를 사용하세요.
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

- 조직 모드에서는 공개 저장소 접근이 차단된 비공개 전용 기본 러너 그룹 또는 같은 조건을 만족하는 `MiniRunner` 그룹이 필요합니다. 대상 저장소, 인증 정보, Docker 컨텍스트나 라벨을 바꾸기 전에 일시정지하고 모든 작업이 끝날 때까지 기다리세요.
- Linux는 다이제스트로 고정한 공식 러너 이미지를 사용합니다. 필요한 빌드 도구는 워크플로에서 설치하세요. 저장소 모드의 캐시는 저장소와 OS별로 분리되며, 조직 모드는 작업마다 별도의 임시 캐시를 씁니다.
- macOS 네이티브 모드는 `~/.local/share/minirunner/actions-runner`에 압축을 푼 러너가 필요합니다. 각 워커의 실행 폴더와 HOME은 분리되지만 로그인한 사용자의 권한으로 실행됩니다. 신뢰하는 작업만 전용 계정에서 실행하세요.
- 월간 실행 비용은 GitHub가 제공한 Actions 실행 시간 항목의 할인 후 청구액입니다.

### 선택적 통합 테스트

Apple Silicon Mac에서 기본값인 Colima를 사용하거나 Docker Desktop을 쓰려면 `MINIRUNNER_TEST_RUNTIME=docker`를 지정하세요. 테스트는 홈 아래 별도 폴더에서 실행합니다. macOS 기본 임시 경로는 가상 머신에서 보이지 않을 수 있습니다. 작업 및 캐시 폴더를 쓰기 가능 상태로 공유하세요. 동시 실행 검증은 `MINIRUNNER_TEST_JOBS=2`로 설정합니다. 첫 명령은 컨테이너 내부의 네트워크를 끄고 마운트와 훅을 검사합니다. 두 번째 명령은 네트워크가 차단된 실제 컨테이너와 가상 등록 정보로 감독 프로세스의 비정상 종료와 복구를 검사합니다. 세 번째 명령은 실제 GitHub 작업을 실행합니다. 신뢰할 수 있는 전용 비공개 저장소 기본 브랜치에 [테스트 워크플로](../examples/smoke.yml)를 `.github/workflows/smoke.yml`로 저장하세요. GitHub CLI 계정에는 러너 관리와 워크플로 실행 권한이 필요합니다. 테스트는 빈 대기열에서 시작해 작업을 요청하고 작업 중 감독 루프를 다시 시작해 복구와 정리를 확인합니다.

```sh
cargo test -p minirunner-core docker_mounts_and_hooks -- --ignored
cargo test -p minirunner-core --lib docker_recovers_after_supervisor_exit -- --ignored
MINIRUNNER_TEST_REPO=owner/repo cargo test -p minirunner-core --test live_runner -- --ignored --nocapture
```
