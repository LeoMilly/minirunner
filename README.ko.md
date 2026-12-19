<p align="center"><img src="resources/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>Apple Silicon Mac에서 비공개 저장소의 GitHub Actions 작업을 실행하세요.</strong><br>
Rune 대시보드에서 Rust 데몬이 관리하는 Colima 기반 Linux 러너를 확인할 수 있습니다.</p>
<p align="center"><a href="README.md">English</a> · <a href="#시작하기">시작하기</a> · <a href="examples/ci-workflow.yml">워크플로 예제</a> · <a href="docs/operations.ko.md">운영 가이드</a></p>

![Rune 개요 화면에서 워커 2개 중 1개가 실행 중이고 1개가 대기 중인 모습](docs/screenshots/overview.png)

**지금 이 Mac에서 빌드를 하나 더 실행할 수 있을까요?** 화면의 **Running**은 1, **Free slots**도 1입니다. 다음 작업은 이 Mac의 `minirunner-linux`에서 실행할 수 있습니다. 두 슬롯이 모두 차면 워크플로가 GitHub의 `ubuntu-latest`를 선택합니다.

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

### 3 · 첫 빌드 실행

**Router → Copy workflow YAML**을 누르세요. 새 워크플로는 [전체 예제](examples/ci-workflow.yml)를 비공개 저장소의 `.github/workflows/ci.yml`로 저장하면 됩니다. 기존 워크플로라면 `jobs` 아래에 `route` 작업을 추가하고, 러너를 자동으로 선택할 작업에 다음 두 줄을 넣으세요.

```yaml
needs: route
runs-on: ${{ needs.route.outputs.runner }}
```

![라우터에서 상태 변수, Mac과 GitHub의 라벨, YAML 복사 버튼을 확인하는 화면](docs/screenshots/router.png)

GitHub에서 먼저 실행되는 `route` 작업이 `MINIRUNNER_STATE`를 읽습니다. 로컬 라벨이 일치하고 상태 정보가 최신이며 빈 슬롯이 있을 때만 Mac을 선택합니다. 기본 유효 시간은 5분입니다. GitHub가 실제로 작업을 배정할 때까지는 슬롯이 예약되지 않습니다.

> **이전 버전에서 옮기셨나요?** 기존 워크플로의 `route` 작업도 새 예제로 교체해야 예전 외부 러너 라벨이 남지 않습니다. GitHub에서 실행되는 라우팅 작업과 대체 빌드는 포함된 시간을 소모하거나 비용이 발생할 수 있습니다. MiniRunner는 지출 한도를 강제하지 않습니다.

## 실행 중인 작업과 캐시 확인

`main`에 푸시한 뒤 예제의 빌드 로그에 찍힌 `RUNNER_NAME`과 **Workers**의 ID를 비교하세요. 아래에서는 `w1`이 `next-build`를 실행하고 `w2`는 대기 중입니다. **Pause**를 누르면 새 슬롯 제공을 중지하고 진행 중인 작업은 끝까지 실행합니다. **Resume**을 누르면 대기 러너를 다시 채웁니다.

![작업 중인 워커와 대기 중인 워커](docs/screenshots/workers.png)

일회용 러너는 작업 하나를 처리합니다. 러너가 종료되면 작업 폴더를 삭제하고 저장소별 캐시는 다음 빌드에 재사용합니다. **Cache**에서 용량과 잠금 상태를 확인하세요. 워커가 사용 중인 경로는 정리 대상에서 제외합니다.

![캐시 항목의 용량과 잠금 상태](docs/screenshots/cache.png)

대시보드를 닫아도 데몬은 계속 실행됩니다. 작업이 끝난 뒤 데몬까지 종료하려면 `minirunner stop`을 실행하세요. [CLI·런타임 설정·통합 테스트 →](docs/operations.ko.md) · [MIT 라이선스](LICENSE)
