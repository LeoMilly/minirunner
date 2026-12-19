<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Apple Silicon Mac에서 비공개 저장소의 GitHub Actions 작업을 실행하세요.</strong><br>
Rune 대시보드에서 Rust 데몬이 관리하는 Colima 기반 Linux 러너를 확인할 수 있습니다.</p>
<p align="center"><a href="README.md">English</a> · <a href="#시작하기">시작하기</a> · <a href="examples/ci-workflow.yml">워크플로 예제</a> · <a href="docs/operations.ko.md">운영 가이드</a></p>

![Rune 개요 화면에서 워커 2개 중 1개가 실행 중이고 1개가 대기 중인 모습](docs/screenshots/overview.png)

**지금 이 Mac에서 빌드를 하나 더 실행할 수 있을까요?** 화면의 **Running**은 1, **Free slots**도 1입니다. 다음 작업은 이 Mac의 `minirunner-linux`에서 실행할 수 있습니다. 두 슬롯이 모두 차면 다음 작업은 GitHub 대기열에서 기다립니다.

*스크린샷 7장은 앱에서 사용하는 Rune 화면에 예시 데이터를 넣어 캡처했습니다. 실제 인증 정보와 비공개 빌드 로그는 포함하지 않았습니다.*

## 시작하기

Apple Silicon Mac에 Rust와 Xcode 명령줄 도구를 설치한 뒤 저장소 루트에서 아래 명령을 실행하면 메뉴 막대 앱이 열립니다.

```sh
cargo run --locked --release
```

설치 파일이 필요하면 [패키징 스크립트](scripts/package-macos.sh)를 실행하거나 [Release 워크플로](.github/workflows/release-macos.yml)의 성공한 실행에서 `MiniRunner-dmg` 아티팩트를 받으세요. [빌드와 서명 방법](docs/operations.ko.md#빌드)

### 1 · 런타임 선택

기본값은 **Colima**입니다. Homebrew가 설치돼 있다면 **Install and start Colima**를 눌러 Linux 가상 머신을 준비하세요. Docker Desktop을 이미 사용한다면 직접 실행한 뒤 **Docker Desktop**을 선택하세요. MiniRunner는 Docker 명령마다 선택한 컨텍스트를 지정합니다.

![Colima가 선택된 Rune 설정 화면과 Docker Desktop 선택 버튼](docs/screenshots/setup.png)

### 2 · GitHub 연결과 워커 설정

| 비공개 저장소 연결 | 워커와 메모리 설정 |
| --- | --- |
| [![저장소 이름과 비어 있는 토큰 입력란](docs/screenshots/github.png)](docs/screenshots/github.png) | [![슬롯 2개에 각각 6GB를 할당한 설정](docs/screenshots/limits.png)](docs/screenshots/limits.png) |
| `owner/repository`와 GitHub 개인 액세스 토큰을 입력합니다. 토큰은 macOS 키체인에 저장됩니다. 워크플로와 참여자를 신뢰할 수 있는 저장소만 연결하세요. | 예시는 6GB 슬롯 2개입니다. 가용 메모리가 적다면 4GB 슬롯 1개로 시작하세요. **Finish setup**을 누르고 **Free slots**가 1 이상이 되는지 확인합니다. |

저장소용 토큰은 대상 비공개 저장소에 **Administration**과 **Variables** 읽기·쓰기 권한, **Actions** 읽기 권한이 필요합니다. [조직 모드와 설정 파일](docs/operations.ko.md#설정)

### 3 · 워크플로에 한 줄 추가

**Workflow → Copy runs-on**을 눌러 기존 작업의 `runs-on`을 아래 한 줄로 교체하세요. 새 워크플로라면 [기본 예제](examples/ci-workflow.yml)를 비공개 저장소의 `.github/workflows/ci.yml`로 저장하세요.

```yaml
runs-on: minirunner-linux
```

GitHub가 이 라벨을 가진 온라인 유휴 러너를 선택합니다. Mac이 꺼져 있거나 러너가 모두 사용 중이면 작업은 대기합니다. 기존 Router에서 옮길 때는 해당 작업의 `needs`에서 `route`만 빼고, 아무 작업도 사용하지 않는 `route` 작업은 삭제하세요.

![Workflow 화면의 runs-on 복사 버튼과 선택 기능인 Router](docs/screenshots/router.png)

**작업 4개가 동시에 들어오면?** 기본 설정에서는 유휴 러너 1개가 먼저 작업을 받습니다. 자원이 충분하면 두 번째 러너가 시작되어 최대 2개까지 동시에 실행합니다. 남은 작업은 새 러너가 준비될 때마다 GitHub가 배정합니다. 접수 순서는 보장되지 않습니다. 순서가 중요하면 같은 워크플로에서 `needs`로 선행 작업을 지정하세요.

**Current limit / max**는 지금 허용되는 동시 실행 수와 설정한 상한입니다. CPU 사용률이 높아지거나 여유 메모리가 줄면 새 작업을 받을 수 있는 수가 줄어듭니다. 이미 실행 중인 작업은 끝까지 진행합니다.

### 선택 기능 · Mac, GitHub, Blacksmith에 작업 분배

[Router 예제](examples/router-workflow.yml)를 사용하거나 **Workflow → Copy Router jobs YAML**로 기존 워크플로에 `jobs` 블록을 병합하세요. 기본값은 작업 1개입니다. 한 번의 실행에서 독립적인 테스트 4개를 나누려면 다음과 같이 설정하세요.

1. 예제의 `JOB_COUNT`를 `"4"`로 바꾸고 빌드 단계에서 `matrix.shard`(0~3)로 테스트를 나누세요. 같은 배포를 여러 번 실행하지 않도록 주의하세요.
2. [Blacksmith](https://docs.blacksmith.sh/)를 저장소에 연결한 뒤 GitHub Actions 변수에 `MINIRUNNER_BLACKSMITH=true`와 `MINIRUNNER_GITHUB_SLOTS=1`을 설정하세요.
3. 유휴 슬롯이 2개이고 GitHub 포함 사용량이 충분하면 Mac 2개, GitHub 1개, Blacksmith 1개로 나뉩니다. GitHub 한도를 확인할 수 없거나 부족하면 해당 작업도 Blacksmith로 갑니다. Blacksmith를 끄면 남은 작업은 Mac을 기다립니다.

**기존 Router는 최신 예제로 교체하세요.** 배정 작업은 Mac에서 실행하므로 Mac이 오프라인이면 대기합니다. 개인 저장소는 토큰에 **Plan 읽기** 권한이 필요합니다. [GitHub Free 포함액](https://docs.github.com/en/billing/reference/product-usage-included)을 기준으로 추정하며 보고 지연이나 동시 실행으로 초과할 수 있습니다. 비용 차단을 위해 GitHub Actions 예산의 초과 사용 중지를 설정하세요. Blacksmith는 별도 과금됩니다. [배정 기준과 제한](docs/operations.ko.md#라우팅)

## 실행 중인 작업과 캐시 확인

`main`에 푸시한 뒤 예제의 빌드 로그에 찍힌 `RUNNER_NAME`과 **Workers**의 ID를 비교하세요. 아래에서는 `w1`이 `next-build`를 실행하고 `w2`는 대기 중입니다. **Pause**를 누르면 새 슬롯 제공을 중지하고 진행 중인 작업은 끝까지 실행합니다. **Resume**을 누르면 대기 러너를 다시 채웁니다.

![작업 중인 워커와 대기 중인 워커](docs/screenshots/workers.png)

일회용 러너는 작업 하나를 처리합니다. 러너가 종료되면 작업 폴더를 삭제하고 저장소별 캐시는 다음 빌드에 재사용합니다. **Cache**에서 용량과 잠금 상태를 확인하세요. 워커가 사용 중인 경로는 정리 대상에서 제외합니다.

![캐시 항목의 용량과 잠금 상태](docs/screenshots/cache.png)

대시보드를 닫아도 데몬은 계속 실행됩니다. 작업이 끝난 뒤 데몬까지 종료하려면 `minirunner stop`을 실행하세요. [CLI·런타임 설정·통합 테스트 →](docs/operations.ko.md) · [MIT 라이선스](LICENSE)
