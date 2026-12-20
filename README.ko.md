<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Apple Silicon Mac에서 비공개 저장소의 GitHub Actions 작업을 실행하세요.</strong><br>
Rune 대시보드에서 Rust 데몬이 관리하는 Colima 기반 Linux 러너를 확인할 수 있습니다.</p>
<p align="center"><a href="README.md">English</a> · <a href="#시작하기">시작하기</a> · <a href="examples/ci-workflow.yml">워크플로 예제</a> · <a href="docs/operations.ko.md">운영 가이드</a></p>

![두 저장소가 동시 실행 한도 2개를 공유하는 Rune 대시보드](docs/screenshots/overview.png)

**여러 비공개 저장소가 Mac 한 대를 공유합니다.** 예시에서는 두 슬롯 중 하나가 사용 중입니다. 다른 저장소에서 작업이 들어오면 남은 슬롯에 일회용 러너를 만들 수 있습니다. 기본 Local 모드에는 Actions 변수나 별도 서버가 필요 없습니다.

*Rune 화면 9장은 예시 데이터로 캡처했습니다.*

## 시작하기

Apple Silicon Mac에 Rust와 Xcode 명령줄 도구를 설치한 뒤 저장소 루트에서 아래 명령을 실행하면 메뉴 막대 앱이 열립니다.

```sh
cargo run --locked --release
```

설치 파일이 필요하면 [패키징 스크립트](scripts/package-macos.sh)를 실행하거나 [Release 워크플로](.github/workflows/release-macos.yml)의 성공한 실행에서 `MiniRunner-dmg` 아티팩트를 받으세요. [빌드와 서명 방법](docs/operations.ko.md#빌드)

### 1 · 런타임 선택

**Colima** 또는 **Docker Desktop**을 선택하세요. Colima에는 Docker CLI도 필요합니다. Homebrew를 사용한다면 `brew install colima docker`와 `colima start --activate=false`를 실행하세요. Docker Desktop은 앱을 열고 엔진이 시작되면 **다시 검사**를 누르세요. **다음**을 누르면 기본 컨텍스트 변경 없이 선택한 엔진을 다시 확인합니다.

**컨테이너**에서 저장된 실행 환경의 실행 중인 컨테이너를 확인하고 **새로고침**으로 갱신하세요. Compose와 Buildx는 해당 도구를 쓰는 작업에만 필요합니다. Docker 자격 증명 도우미는 GitHub 러너 인증과 별도로 레지스트리 로그인을 저장합니다. 설정된 도우미가 없으면 공개 이미지도 받지 못할 수 있습니다. PATH에 도우미를 복구하거나 Docker의 `credsStore`와 `credHelpers` 설정을 확인하세요.

**CI에서 Docker Compose 사용**을 선택하면 이 Mac에서 `docker compose version` 확인이 필요합니다. **도구 확인 및 설치**에서 필요한 패키지만 선택하고 Homebrew 출처와 명령을 확인한 뒤 **선택한 도구를 터미널에서 설치**를 누르세요. 터미널 작업이 끝나면 **다시 검사**를 누르세요. Homebrew가 없다면 [brew.sh](https://brew.sh)를 참고해 직접 설치하세요. 이 설정은 워크플로를 바꾸거나 워커 컨테이너에 도구를 설치하지 않습니다.

![Colima가 선택된 Rune 설정 화면과 Docker Desktop 선택 버튼](docs/screenshots/setup.png)

### 2 · 저장소와 실행 한도 선택

1. **새 앱**, **앱 가져오기** 또는 **저장된 앱**을 선택하세요. 조직 또는 개인 계정을 고른 뒤 같은 소유자의 비공개 저장소를 입력하세요 (예: `acme/web, acme/api`).
2. **범위 및 권한 검토**에서 대상과 기능을 확인하세요. 새 앱은 GitHub에서 위 저장소만 선택하고, 기존 앱은 앱 ID와 설치 ID를 입력한 뒤 로컬 PEM을 선택하세요. **GitHub에서 확인**을 눌러 승인 범위를 확인하세요.
3. 슬롯과 메모리를 설정한 뒤 **새 키체인 항목 저장 및 러너 활성화**를 승인하세요. [권한 및 복구 안내](docs/organization-approval.md)

| 저장소 선택 | Mac 전체 실행 한도 |
| --- | --- |
| ![비공개 저장소 선택](docs/screenshots/github.png) | ![워커 2개와 슬롯당 6GB](docs/screenshots/limits.png) |

**Use PAT**도 지원합니다. `owner/web, owner/api`처럼 입력하고 **Administration** 읽기·쓰기와 **Actions** 읽기 권한을 부여하세요. 기본 배정에는 Variables 권한이 필요 없습니다. 인증 정보는 macOS 키체인에 저장합니다. [기존 설정 이전 및 우선순위](docs/operations.ko.md#설정)

### 3 · 워크플로에 한 줄 추가

**Workflow → Copy runs-on**을 눌러 기존 작업의 `runs-on`을 아래 한 줄로 교체하세요. 새 워크플로라면 [기본 예제](examples/ci-workflow.yml)를 비공개 저장소의 `.github/workflows/ci.yml`로 저장하세요.

```yaml
runs-on: minirunner-linux
```

GitHub가 이 라벨을 가진 온라인 유휴 러너를 선택합니다. Mac이 꺼져 있거나 러너가 모두 사용 중이면 작업은 대기합니다. 기존 Router에서 옮길 때는 해당 작업의 `needs`에서 `route`만 빼고, 아무 작업도 사용하지 않는 `route` 작업은 삭제하세요.

![Workflow 화면의 runs-on 복사 버튼과 선택 기능인 Router](docs/screenshots/router.png)

**작업 4개가 동시에 들어오면?** MiniRunner는 기본적으로 10초마다 저장소 하나를 순서대로 확인합니다. 실행 한도가 2개면 최대 2개가 실행되고, 나머지는 GitHub에서 기다립니다. 하나가 종료되면 대기 중인 저장소들의 가중치와 이전 배정 횟수를 기준으로 다음 러너를 만듭니다. 실행 순서를 강제하려면 `needs`를 사용하세요.

**Repositories**에서 최근 대기열 표본, 실행 중인 작업, 종료된 작업과 추정 실행 가치를 확인하세요. 금액은 로컬 실행 시간을 Linux 호스팅 단가로 환산한 값입니다. 무료 사용량과 실제 청구액은 반영하지 않습니다.

![저장소별 작업과 예상 실행 비용](docs/screenshots/repositories.png)

**Current limit / max**는 지금 허용되는 동시 실행 수와 설정한 상한입니다. CPU 사용률이 높아지거나 여유 메모리가 줄면 새 작업을 받을 수 있는 수가 줄어듭니다. 이미 실행 중인 작업은 끝까지 진행합니다.

### 선택 기능 · Mac → GitHub → Blacksmith

**Runner priority**에서 **Hybrid routing**과 **Publish state**를 켜고 **Save priority**를 누르세요. 한 Mac에 연결된 개인 비공개 저장소 또는 조직의 비공개 러너 그룹에 같은 순서를 적용합니다. 한 번에 한 소유자만 연결됩니다. 단순히 `runs-on: minirunner-linux`를 쓰는 작업은 계속 로컬 전용입니다.

![Mac 우선, GitHub 무료 잔액, Blacksmith 예산 설정](docs/screenshots/priority.png)

**기존 배정 YAML을 교체하세요.** CI마다 `ubuntu-slim`에서 한 번 확인합니다. GitHub 무료 포함액에서 1분짜리 배정 100회분($0.20)과 현재 배정분을 남긴 뒤, 31분짜리 Linux 빌드 비용($0.186)까지 확보될 때만 GitHub로 보냅니다. GitHub를 끄거나 잔액·동시 한도가 부족할 때는 조직 저장소에서 명시적으로 켠 Blacksmith도 확인합니다. GitHub 사용량 조회가 실패하면 남는 작업은 Mac에서 기다립니다.

**동시 한도와 대기 시간**은 선택 사항입니다. 공급자별 한도를 비우면 예산만 적용하고 0을 입력하면 새 배정을 막습니다. 한도를 지정하면 연결된 저장소의 실행·대기 작업과 최근 120초의 예약을 차감합니다. 대기 시간을 1~15초로 설정하면 자리가 부족할 때 배정 전에 다시 확인합니다. 기본값은 0초입니다. [조회 범위와 오프라인 조건](docs/operations.ko.md#라우팅)을 확인하세요.

**실행 전 [공유 장부 설정](docs/operations.ko.md#라우팅)이 필요합니다.** 소유자별 비공개 `minirunner-ledger` 저장소에 예약마다 커밋이 생깁니다. 장부 쓰기 전용 토큰과 사용량·상태 읽기 토큰을 각 호출 저장소에 설정하세요. 상태 또는 장부를 확인할 수 없으면 빌드는 Mac에서 기다립니다.

1. [공통 배정 워크플로](.github/workflows/route.yml)를 비공개 저장소의 `.github/workflows/route.yml`로 복사하세요. [호출 예제](examples/hybrid.yml)를 `.github/workflows/ci.yml`로 저장하거나 기존 `jobs`에 병합하세요. 기존 `steps`와 선행 작업 조건은 유지하세요.
2. 여러 저장소가 한 사본을 공유하려면 공통 파일을 접근 가능한 저장소에 게시한 뒤 `uses: OWNER/REPO/.github/workflows/route.yml@COMMIT_SHA`처럼 실제 커밋을 지정하세요. 아래는 단일 작업용입니다.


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

**작업 6개 예시**에서 호출 예제의 `job_count: 6`과 `matrix.shard`를 사용하면 Mac 2개, GitHub 예상 잔액 3개, Blacksmith 1개로 나눌 수 있습니다. Blacksmith를 끄면 마지막 작업은 Mac에서 기다립니다. 같은 배포를 여러 번 실행하지 않도록 테스트를 실제로 분할하세요.

- GitHub 사용량을 읽을 수 없으면 GitHub 호스팅을 건너뜁니다. 개인은 **Plan 읽기**가 있는 PAT, 조직은 **Administration 읽기**가 가능한 인증 정보가 필요합니다.
- Blacksmith는 별도로 설치해야 하며 기본값은 꺼짐입니다. 월 $10은 활성화할 때 적용되는 예약 한도의 초기값입니다. 공급자의 청구 차단 설정은 별도로 확인하세요.
- [단일 파일 예제](examples/router-workflow.yml)도 같은 장부를 사용합니다. [오프라인 전환](examples/offline-fallback.yml)은 Actions 변수 `MINIRUNNER_OFFLINE_FALLBACK=true`로 켭니다. 이때 여유 슬롯이 표시되면 최대 24초 동안 새 상태를 기다립니다. 배정 후 꺼진 Mac의 작업은 자동 이동하지 않습니다.

- Mac이 꺼졌을 때 Blacksmith를 사용하는 옵션은 기본적으로 꺼져 있습니다. 조직 저장소에서 앱 설정과 저장소 변수 `MINIRUNNER_OFFLINE_BLACKSMITH=true`를 모두 켜야 합니다. 오프라인에서는 동시 한도를 지정한 외부 공급자를 사용하지 않습니다.

## 실행 중인 작업과 캐시 확인

**개요**에서 실행 중인 작업, 유휴 러너, 새로 생성할 수 있는 러너 수와 예약을 구분합니다. `—`는 조회할 수 없는 값입니다. 공유 장부의 예약 수는 앱에서 읽지 않습니다. [MacBook과 iPhone에서 상태 확인](status/README.md#temporary-browser-check) 기능은 별도 도구이며 기본적으로 꺼져 있습니다.

`main`에 푸시한 뒤 예제의 빌드 로그에 찍힌 `RUNNER_NAME`과 **Workers**의 ID를 비교하세요. 아래에서는 `w1`이 `next-build`를 실행합니다. **Pause**를 누르면 새 슬롯 제공을 중지하고 진행 중인 작업은 끝까지 실행합니다. **Resume**을 누르면 대기열 확인을 재개합니다.

![작업 중인 워커](docs/screenshots/workers.png)

일회용 러너는 작업 하나를 처리합니다. 러너가 종료되면 작업 폴더를 삭제하고 저장소별 캐시는 다음 빌드에 재사용합니다. **Cache**에서 용량과 잠금 상태를 확인하세요. 워커가 사용 중인 경로는 정리 대상에서 제외합니다.

![캐시 항목의 용량과 잠금 상태](docs/screenshots/cache.png)

대시보드를 닫아도 데몬은 계속 실행됩니다. 작업이 끝난 뒤 데몬까지 종료하려면 `minirunner stop`을 실행하세요. [CLI·런타임 설정·통합 테스트 →](docs/operations.ko.md) · [MIT 라이선스](LICENSE)
