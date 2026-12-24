<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Apple Silicon Mac 한 대로 여러 비공개 저장소의 GitHub Actions를 실행하세요.</strong></p>
<p align="center"><a href="README.md">English</a> · <a href="docs/getting-started.ko.md"><strong>처음 쓰기</strong></a> · <a href="#시작하기">시작하기</a> · <a href="#무료-러너-풀">무료 러너 풀</a> · <a href="#github-자동-배정">GitHub 자동 배정</a> · <a href="docs/operations.ko.md">운영 가이드</a></p>

![Mac 한 대의 실행 중인 작업, 여유 슬롯, 대기열과 리소스를 보여 주는 Rune 대시보드](docs/screenshots/overview-ko.png)

처음 설치하면 **고정 러너**가 선택됩니다. 러너 수는 **1~8개** 중에서 고르며 기본값은 **2개**입니다. 고정 러너로 한 곳 또는 여러 저장소의 작업을 받을 수 있습니다. 일회용 러너를 쓰거나 GitHub·Blacksmith까지 연동하려면 **자동 분산**을 선택하세요. 업데이트하면 기존 연결을 유지합니다.

| 운영 방식 | GitHub 연결 | 빈 러너가 없을 때 |
| --- | --- | --- |
| **고정 러너** | GitHub CLI로 저장소별 러너 또는 조직 그룹을 등록해 재사용 | 같은 라벨의 다른 러너가 없으면 대기 |
| **자동 분산** | GitHub 앱으로 여러 저장소에 작업별 일회용 러너 배정 | 선택한 정책에 따라 대기하거나 새 작업을 외부 러너로 배정 |

## 시작하기

[한 장 안내서](output/pdf/MiniRunner-Modes.ko.pdf) · [GitHub 등록과 첫 작업](docs/getting-started.ko.md) · [배정 원리](docs/getting-started.ko.md#배정-원리) · [운영 방식 전환](docs/getting-started.ko.md#기존-연결-바꾸기)

[릴리스 워크플로](.github/workflows/release-macos.yml)에서 `MiniRunner-dmg` 아티팩트를 받아 MiniRunner를 응용 프로그램 폴더로 옮기세요. 직접 빌드하려면 Rust와 Xcode 명령줄 도구를 설치한 뒤 `cargo run --locked --release`를 실행하세요. [빌드 및 서명](docs/operations.ko.md#빌드)

**이 Mac**에서 Colima, [OrbStack](https://orbstack.dev/download), Docker Desktop 중 **사용 가능**한 환경 하나를 선택하고 **GitHub 연결로 계속**을 누르세요. OrbStack을 처음 쓰면 설치 후 앱을 한 번 여세요. 터미널에서는 `minirunner connect --runtime orbstack --fixed acme/web`으로 시작할 수 있습니다. [실행 환경 변경과 Docker 재연결](docs/operations.ko.md#맥미니에서-docker-연결-확인)

![고정 러너와 자동 분산을 선택하는 Rune 화면](docs/screenshots/github-fixed-ko.png)

### 고정 러너

1. [GitHub CLI](https://cli.github.com/)를 설치하고 터미널에서 `gh auth login`으로 저장소 관리자 계정에 로그인하세요.
2. **고정 러너 → 저장소별 등록**에서 `acme/web`처럼 이름이나 GitHub 주소를 입력하세요. 여러 곳은 `acme/web, acme/api`처럼 쉼표로 구분합니다. 조직에 공유 그룹이 있다면 **조직 러너 그룹**에서 조직과 그룹 이름을 입력하세요.
3. **확인 및 시작**에서 **고정 러너 수**를 고르고 러너당 메모리를 확인하세요. 예를 들어 4를 고르면 **러너 4개로 시작**이 표시됩니다. GitHub의 **Settings → Actions → Runners**에서 `mr-fixed-`로 시작하는 러너를 확인하세요.

![고정 러너 수 1~8개와 러너당 메모리를 고르는 화면](docs/screenshots/fixed-review-ko.png)

나중에 바꾸려면 **일시정지**를 누르고 모든 러너가 종료된 후 **러너 운영 방식 → 러너 수 변경**을 여세요. 수를 고르고 저장한 뒤 **다시 시작**을 누르세요. 수를 줄일 때 남은 등록은 오프라인으로 보관하고, 늘릴 때 재사용합니다. [러너 수 변경 안내](docs/getting-started.ko.md#고정-러너-수-바꾸기)

```yaml
runs-on: self-hosted
```

이 한 줄이면 GitHub가 조건에 맞는 빈 러너를 고릅니다. Mac이 꺼져 있어도 외부 호스팅으로 자동 전환되지 않습니다. 같은 라벨을 쓰는 다른 자체 호스팅 러너도 받을 수 있습니다.

**신뢰하는 비공개 저장소만 연결하세요.** 작업 사이에 파일이 남을 수 있고, 러너 인증 정보는 Docker 볼륨에 저장됩니다. MiniRunner에 앱 개인 키나 PAT를 추가하지 않습니다. GitHub CLI는 자체 로그인에 키체인을 쓸 수 있습니다. 비공개 상태를 주기적으로 확인하므로 로그인을 유지하세요. [격리와 보안](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners)

### 여러 저장소에서 고정 러너 쓰기

비공개 저장소 3개가 Mac에서 동시에 최대 2개 작업을 실행하는 예입니다.

| 선택 | GitHub에 등록되는 수 | 대기 작업을 처리하는 방법 |
| --- | --- | --- |
| **저장소별 등록** | 저장소마다 2개씩 총 6개 | MiniRunner가 대기열을 확인해 빈자리만 옮깁니다. 사용하지 않는 등록은 오프라인입니다. |
| **조직 러너 그룹** | 조직에 총 2개 | GitHub가 그룹에 허용한 저장소의 작업을 같은 두 러너에 배정합니다. |

조직은 먼저 GitHub의 **Settings → Actions → Runner groups**에서 **Selected repositories**를 고르고 공개 저장소 접근을 끄세요. 두 방식 모두 별도 배정 작업이나 Cloudflare 없이 실행됩니다. [계정별 등록 순서와 예시](docs/getting-started.ko.md#여러-저장소에서-고정-러너-공유)

![저장소별 배정과 대기 작업 확인](docs/screenshots/fixed-projects-ko.png)

### 자동 분산

**개인** 또는 **조직**을 선택하고 실행 정책을 고르세요. **GitHub 연결하기**를 누르면 내 계정이나 조직이 소유하는 비공개 GitHub 앱 등록 화면이 열립니다. **Only select repositories**에서 신뢰하는 저장소를 고른 뒤 **Install**을 누르세요. MiniRunner에서 권한과 작업 수를 검토하고 **키체인에 저장하고 시작**을 누릅니다.

GitHub 앱에는 저장소 **Administration 읽기·쓰기**, **Actions 및 Metadata 읽기**가 필요합니다. 조직의 무료 러너 풀과 GitHub 자동 배정은 **Variables 읽기·쓰기**를 추가로 사용합니다. 조직의 무료 러너 풀에는 예산 조회를 위한 **조직 Administration 읽기**도 필요합니다. 워크플로를 쓸 권한은 요구하지 않습니다. 기존 개인 키나 PAT는 **기존 앱 · 고급 설정**에서 연결합니다. [조직 승인과 권한 검토](docs/organization-approval.md)

**기존 연결은 유지됩니다.** 이미 앱을 쓰는 팀은 **기존 앱 · 고급 설정 → [팀에서 등록한 앱 사용](docs/quick-connect.ko.md)**을 고르세요. [공개 앱 링크로 연결](docs/public-app.ko.md)은 운영자에게 GitHub에서 허용한 전체 저장소의 관리 권한을 맡겨도 될 때만 선택하세요. [내 앱으로 전환하고 이전 권한 정리하기](docs/getting-started.ko.md#기존-연결-바꾸기)

### 첫 작업 실행

연결 직후 열리는 **워크플로 → 첫 실행**에서 저장소를 고르고 **복사하고 GitHub 편집기 열기**를 누르세요. 편집기가 비어 있으면 복사된 YAML을 붙여 넣으세요. 내용을 검토하고 기본 브랜치에 `.github/workflows/minirunner.yml`로 커밋합니다.

앱에서 **최근 실행 확인**을 누르면 결과와 로그 링크가 표시됩니다. 테스트는 저장소 코드를 내려받지 않고 러너 이름과 운영체제, 아키텍처만 출력합니다. 다시 실행하려면 GitHub의 **Actions → MiniRunner check → Run workflow**를 여세요.

![테스트 파일을 만들고 최근 실행을 확인하는 워크플로 화면](docs/screenshots/router-auto-ko.png)

### 기존 CI를 이 Mac에서 실행

고정 모드는 `runs-on: self-hosted`를 사용합니다. **자동 분산 → 이 Mac만**은 아래 기본 라벨을 사용합니다. 현재 설정은 **워크플로 → 기존 CI**에서 복사하세요. [로컬 예제](examples/ci-workflow.yml)

```yaml
runs-on: minirunner-linux
```

## 무료 러너 풀

조직 소유 비공개 저장소를 연결할 때 **무료 러너 풀**을 선택하고 [서비스별 $0 지출 차단](docs/getting-started.ko.md#무료-러너-풀)을 확인하세요. **워크플로 → 기존 CI**에서 이 한 줄을 복사하면 됩니다.

```yaml
runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}
```

**Mac 두 자리 → GitHub → Blacksmith → 자체 호스팅 대기** 순서입니다. Mac이 저장소 변수에 다음 라벨을 게시합니다. Mac이 켜져 있으면 별도 배정 작업이나 서버가 필요 없습니다. 개인 계정의 풀은 `runs-on: self-hosted`로 자체 호스팅만 사용합니다.

**Mac이 꺼져도 전환하려면** [Cloudflare Worker](cloudflare/standby/README.md)를 한 번 배포하고 **러너 우선순위 → 오프라인 전환 → 신호 켜기**를 누르세요. 종료 신호를 받거나 마지막 신호가 90초를 넘기면 1분 주기로 새 작업에 쓸 라벨을 확인합니다. 기본값은 꺼짐입니다.

동시에 시작한 작업은 같은 값을 읽을 수 있고, 이미 선택한 라벨은 바뀌지 않습니다. 강제 종료나 네트워크 장애 뒤에는 마지막 변수 값이 남을 수 있습니다. 다른 자체 호스팅 러너도 이 작업을 받을 수 있으므로 신뢰하는 저장소만 연결하세요. [한 작업 예제](examples/free-pool.yml) · [한도와 전환 절차](docs/operations.ko.md#무료-러너-풀)

![Mac과 두 호스팅 서비스의 가용 여부 및 다음 실행 위치](docs/screenshots/pool-ko.png)

## GitHub 자동 배정

**GitHub 자동 배정**을 선택하고 개요에 여유 슬롯이 게시됐는지 확인하세요. **워크플로 → 기존 CI**에서 [배정 파일](.github/workflows/choose-runner.yml)을 같은 저장소의 `.github/workflows/choose-runner.yml`에 저장한 뒤, 다음처럼 기존 CI에 `route` 작업을 추가합니다. 선행 작업이 있다면 기존 `needs` 목록에 `route`를 추가하세요.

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

- **작업 하나**는 Mac에 자리가 있으면 로컬에서 실행됩니다. [단일 작업 예제](examples/github-auto.yml)
- **병렬 작업**은 한 번에 배정합니다. 여유 슬롯 2개에 작업 5개를 요청하면 Mac에서 2개, GitHub에서 3개를 실행합니다. [행렬 예제](examples/github-auto-matrix.yml)의 `matrix.shard`로 테스트를 분할하세요. 배포처럼 한 번만 해야 하는 작업은 행렬 밖에 두세요.
- **Mac이 꺼지거나** 여유 슬롯 정보가 90초 넘게 갱신되지 않으면 호스팅 러너를 사용합니다. 변수 누락, 잘못된 값 또는 라벨 불일치가 있으면 배정 단계에서 중단합니다.

별도 서버, Cloudflare, 공유 장부, 결제 조회 토큰이 필요 없습니다. 자동 배정에는 자체 예산 한도가 없습니다. 동시 실행된 서로 다른 워크플로가 같은 슬롯을 볼 수 있습니다. Mac의 실행 한도는 유지되므로 초과 작업은 기다립니다. [이미 특정 라벨로 대기 중인 작업](https://docs.github.com/en/actions/reference/runners/self-hosted-runners)은 자동 이전되지 않습니다.

| 기존 CI 연결 | 배정 상태 확인 |
| --- | --- |
| ![단일 작업과 병렬 작업용 예제 복사](docs/screenshots/router-existing-ko.png) | ![GitHub와 Mac의 배정 순서](docs/screenshots/priority-auto-ko.png) |

## 터미널에서 시작하기

앱을 설치했다면 아래 첫 줄로 현재 터미널의 경로를 설정하세요. 소스에서 CLI만 설치하려면 MiniRunner 저장소 루트에서 `cargo install --locked --path crates/minirunner`를 사용하세요.

```sh
export PATH="/Applications/MiniRunner.app/Contents/MacOS:$PATH"
gh auth login
minirunner connect --fixed acme/private-web --count 4
```

`acme/private-web`을 본인의 비공개 저장소 이름으로 바꾸세요. `--count`는 1~8 사이의 정수입니다. 생략하면 처음에는 2개, 이후에는 저장한 수를 씁니다.

최초에 옵션 없이 `minirunner connect`를 실행하면 기존과 같이 비공개 앱을 만듭니다. 조직에서 무료 러너 풀로 처음 연결하려면 `minirunner connect --org acme --pool`을 쓰세요. GitHub 자동 배정은 `--auto`로 선택합니다. 저장된 연결은 `minirunner connect`로 재사용합니다. 터미널에서 시작한 감독 프로세스는 포그라운드로 동작합니다. 다음 명령은 대상 비공개 저장소에서 별도 터미널을 열고 같은 경로를 설정한 뒤 실행하세요.

```sh
minirunner init --print   # 저장 전에 테스트 YAML 확인
minirunner init           # .github/workflows/minirunner.yml 생성
minirunner init --router  # 기존 CI에 자동 배정을 붙일 때만 실행
```

`init`은 기존 파일을 덮어쓰지 않으며 커밋하거나 푸시하지 않습니다. `--local`, `--pool`, `--auto`로 테스트 파일의 방식만 선택할 수 있습니다.

## 운영과 비용

- **캐시 → 설정**에서 여유 공간 기준과 정리할 폴더를 선택하세요. Rust·Flutter·Next.js 빌드 캐시와 Xcode 중간 파일은 24시간, 등록한 macOS 러너의 `.next`와 pnpm 의존성은 7일 이상 지난 뒤 정리 대상이 됩니다. 기본 기준은 30 GiB입니다. [자동 정리와 보호 범위](docs/operations.ko.md#디스크-자동-정리)
- **개요**에서 작업과 여유 슬롯을 확인하고 **저장소**에서 각 프로젝트의 워크플로로 이동하세요. 고정 러너는 다음 작업에 재사용하고, 자동 분산의 일회용 러너는 작업 종료 후 정리합니다. 화면은 Rune으로 예시 데이터를 렌더링했습니다.
- **일시정지**하면 Mac은 새 작업을 받지 않습니다. 자동 배정 워크플로는 GitHub에서 계속 실행될 수 있습니다. 대시보드를 종료해도 감독 프로세스는 유지됩니다. `minirunner status`로 확인하고 `minirunner stop`으로 종료하세요.
- 자동 배정을 끄기 전에는 해당 워크플로를 로컬 라벨로 먼저 변경하세요. [전환과 문제 해결](docs/operations.ko.md#github-자동-배정)
- 여러 저장소 사이에서 슬롯과 비용을 미리 예약해야 한다면 [고급 하이브리드 배정](docs/operations.ko.md#라우팅)을 설정하세요. [다른 기기에서 상태 보기](status/README.md#temporary-browser-check) · [MIT 라이선스](LICENSE)
