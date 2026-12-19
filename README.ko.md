<p align="center"><img src="src-tauri/icons/128x128.png" width="80" alt=""></p>
<h1 align="center">MiniRunner</h1>
<p align="center"><strong>내 Mac에서 비공개 저장소의 GitHub Actions 작업을 실행하세요.</strong><br>
빈 슬롯이 있으면 Mac에서 빌드하고, 모두 사용 중이면 다음 작업을 다른 러너로 보냅니다.</p>
<p align="center"><a href="README.md">English</a> · <a href="#시작하기">시작하기</a> · <a href="examples/ci-workflow.yml">워크플로 예제</a> · <a href="docs/operations.ko.md">운영 가이드</a></p>

![CPU·메모리·디스크 추이와 실행 중인 작업 1개, 빈 슬롯 1개가 보이는 개요 화면](docs/screenshots/ko/overview.png)

**지금 이 Mac에서 빌드할 수 있을까요?** 왼쪽 아래 슬롯을 보면 워커 2개 중 하나는 작업 중이고 하나는 대기 중입니다. 새 작업을 하나 더 받을 수 있습니다. 위쪽 그래프는 최근 리소스 사용량을, 오른쪽 색상 막대는 오늘 실행한 작업 수를 제공자별로 보여줍니다.

*이 안내의 화면은 Tauri 대시보드의 미리보기 모드에서 캡처했습니다. 저장소 이름, 작업 내역, 사용량과 결제 수치는 예시입니다.*

## 빌드가 러너를 선택하는 과정

1. MiniRunner가 일회용 러너를 띄웁니다. GitHub에서 **온라인이며 대기 중**이라고 확인한 러너만 빈 슬롯으로 계산하고, 슬롯 수와 러너 라벨을 Actions 변수 `MINIRUNNER_STATE`에 기록합니다.
2. GitHub의 `ubuntu-latest`에서 작은 `route` 작업이 먼저 실행됩니다. 상태 정보가 최신이고 빈 슬롯이 있으면 Mac을 선택합니다. 그 외에는 대체 라벨이나 워크플로의 기본 라벨을 선택합니다.
3. 러너 하나가 작업 하나를 처리합니다. 러너가 종료되면 MiniRunner가 작업 폴더를 지우고 대기 러너를 다시 채웁니다. 저장소별 캐시는 다음 빌드에서도 쓸 수 있습니다.

## 시작하기

macOS 12 이상을 실행하는 Apple Silicon Mac과 **신뢰할 수 있는 비공개 저장소**를 준비하세요. Linux 작업에는 Colima, Docker Desktop, OrbStack 중 하나가 필요합니다. 화면과 같은 앱을 소스에서 실행하려면 Rust, Node.js, Xcode 명령줄 도구를 설치한 뒤 저장소 루트에서 다음 명령을 실행하세요.

```sh
npm ci
npm run tauri dev
```

[릴리스 워크플로](.github/workflows/release-macos.yml)에서도 Apple Silicon용 DMG를 빌드합니다. [Rune 대시보드와 CLI](docs/operations.ko.md#빌드)는 별도 데몬을 사용하며 화면 구성이 다릅니다.

### 1 · Mac 환경 확인과 GitHub 연결

**환경**에서 디스크 여유 공간과 사용할 런타임의 실행 상태를 확인하세요. 아래는 Colima 설치 전 화면입니다. 아직 런타임이 없다면 **Colima 설치하고 시작**을 누르세요.

<details>
<summary>환경 확인 화면 보기</summary>

![macOS, 메모리, 디스크와 Linux 런타임을 확인하는 설정 마법사](docs/screenshots/ko/setup.png)

</details>

| 비공개 저장소 연결 | 워커와 메모리 설정 |
| :--- | :--- |
| [![저장소 범위와 GitHub 연결 버튼](docs/screenshots/ko/connect.png)](docs/screenshots/ko/connect.png) | [![슬롯 2개, 슬롯당 메모리 4GB로 설정한 워커 화면](docs/screenshots/ko/limits.png)](docs/screenshots/ko/limits.png) |
| **저장소**를 선택하고 `owner/repo`를 입력하세요. **GitHub 원클릭 연결**을 누르고 대상 저장소에 앱을 설치한 뒤 **연결 테스트**로 확인하세요. | 앞에서 실행한 Linux 런타임을 선택하세요. 예시는 슬롯 2개에 각각 4GB를 할당합니다. 여유 메모리가 적다면 **가볍게**를 선택해 4GB 슬롯 하나로 시작하세요. |

### 2 · 워크플로에 러너 선택 단계 추가

**워크플로**에서 **YAML 복사**를 누르고 설정을 마칩니다. 새로 시작한다면 비공개 저장소에 [전체 예제](examples/ci-workflow.yml)를 `.github/workflows/ci.yml`로 저장하세요. 기존 워크플로가 있다면 현재 `jobs` 아래에 `route` 작업을 추가하세요. Mac에서 실행할 작업에는 아래처럼 `needs`와 `runs-on`을 지정합니다.

```yaml
jobs:
  # 여기에 예제의 route 작업을 둡니다.
  build:
    needs: route
    runs-on: ${{ needs.route.outputs.runner }}
    steps:
      - run: echo "Running on $RUNNER_NAME"
```

<details>
<summary>YAML 복사와 자동 재시작 설정 화면 보기</summary>

![라우팅 YAML과 자동 재시작 옵션, 설정 완료 버튼](docs/screenshots/ko/yaml.png)

</details>

### 3 · 첫 빌드 확인

**개요 → 빈 슬롯**이 1 이상이 되면 **지금 동기화**를 누르세요. 비공개 저장소의 `main`에 푸시한 뒤 GitHub Actions 빌드 로그에 출력된 `RUNNER_NAME`과 워커 ID를 비교해 보세요. 아래 화면에서는 `w1`이 `next-build`를 실행하고 `w2`는 대기 중입니다.

![실행 중인 작업과 대기 러너, 동시 실행 제한을 보여주는 워커 탭](docs/screenshots/ko/workers.png)

**빌드 중에 Mac을 비워야 한다면** 개요에서 **일시정지**를 누르세요. MiniRunner가 빈 슬롯을 0으로 알리고 실행 중인 작업은 끝까지 진행합니다. 다시 작업을 받을 때는 **재개**를 누르세요.

## 다음 작업은 어디로 갈까요?

![이 Mac, GitHub Free, 외부 러너 순으로 배치한 라우터 탭](docs/screenshots/ko/router.png)

**라우터**에서 제공자 순서를 정합니다. 예시에서는 Mac이 바쁘면 `ubuntu-latest`를 선택합니다. 결제 정보를 조회할 수 있고 사용량이 설정한 기준에 도달하면 다음 제공자를 선택할 수 있습니다. 실제로 사용할 수 있는 라벨만 추가하세요. 저장소 모드에서는 조직 결제 정보를 조회하지 않습니다.

> 라우팅 변수는 조회 시점의 상태를 보여줍니다. 여러 워크플로가 동시에 같은 슬롯을 선택할 수 있으며, GitHub 대기열에 들어간 작업은 이후 변수 값이 바뀌어도 다른 라벨로 이동하지 않습니다.

## 빌드가 끝나면 무엇이 남을까요?

![도구별 캐시 용량과 잠긴 항목, 정리 한도를 보여주는 캐시 탭](docs/screenshots/ko/cache.png)

**캐시**에서 어떤 도구가 공간을 많이 쓰는지 확인하세요. 예시에서 pnpm 항목은 워커가 사용 중이라 잠겨 있습니다. 정리할 때는 잠긴 항목을 건너뛰고 오래된 항목부터 지웁니다. 저장소 모드는 저장소와 OS별로 캐시를 분리하고, 조직 모드는 작업마다 임시 캐시를 씁니다.

[설정 파일, CLI 명령과 통합 테스트 →](docs/operations.ko.md) · [MIT 라이선스](LICENSE)
