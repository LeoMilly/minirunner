# GitHub 앱으로 간편 연결하기

처음이라면 [내 계정 또는 조직에 전용 앱 만들기](getting-started.ko.md#github-등록)로 시작하세요. 이 문서는 조직에서 기기 로그인을 지원하는 앱을 미리 등록해 구성원에게 제공할 때 사용합니다.

**조직에 앱이 이미 설치돼 있다면 GitHub로 로그인하고 저장소만 확인하세요.** 처음 한 번은 [조직 관리자](#관리자가-한-번만-준비할-것)가 앱을 등록합니다. Mac마다 앱을 만들거나 개인 키를 옮기지 않아도 됩니다.

[팀 앱으로 로그인](#내-mac에서-연결) · [Mac이 꺼졌을 때](#mac이-꺼지면-어떻게-되나요) · [관리자용 Worker 설정](../cloudflare/standby/README.md) · [처음부터 설치하기](getting-started.ko.md)

## 내 Mac에서 연결

여기 나오는 `acme`와 `acme-ci`는 예시입니다. 실제 조직에서 확인한 이름과 주소를 사용하세요.

1. **이 Mac**에서 Colima, OrbStack 또는 Docker Desktop을 확인합니다. **GitHub** 단계에서 **자동 분산 → 조직 → 무료 러너 풀 → 기존 앱 · 고급 설정 → 팀에서 등록한 앱 사용**을 누르세요. 조직용 설치 파일도 이 옵션을 직접 고른 뒤에만 조직명과 앱 이름을 채워 줍니다.
2. 조직 이름과 관리자가 준 앱 주소를 확인합니다. 처음 설치하는 경우 **GitHub에서 앱 설치**를 누르고 **Only select repositories**에서 신뢰하는 비공개 저장소만 고릅니다. 이미 설치돼 있으면 이 단계는 건너뜁니다.
3. **GitHub로 로그인 → 코드 복사 후 GitHub 열기**를 누르세요. 주소가 [github.com/login/device](https://github.com/login/device)인지, 표시된 앱과 게시자가 맞는지 확인한 뒤 코드를 입력하고 승인합니다. 코드를 다른 사람에게 보내지 마세요.
4. MiniRunner로 돌아오면 저장소 목록과 동시 작업 수를 확인하고 **키체인에 저장하고 시작**을 누릅니다. Mac과 가상 머신의 메모리가 충분하면 두 자리를 제안합니다.

| 1. 조직과 앱 확인 | 2. GitHub에서 기기 코드 승인 |
| --- | --- |
| ![조직용 앱 연결 화면](screenshots/github-shared-ko.png) | ![인증 코드 예시 화면](screenshots/github-device-ko.png) |

기기 로그인은 **사용자와 앱 양쪽에 허용된 권한**으로 동작합니다. 선택한 저장소마다 관리자 권한이 필요합니다. 조직 예산을 읽을 수 없으면 GitHub 호스팅을 건너뜁니다. 로그인 정보는 macOS 키체인에서 갱신합니다. 승인이 철회됐거나 갱신 기한이 지났다면 **저장소 → 운영 방식 및 저장소 변경 → 다시 로그인**을 사용하세요. [GitHub 기기 인증](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app#using-the-device-flow-to-generate-a-user-access-token) · [토큰 갱신](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens)

### 기존 CI에 적용

**먼저** [GitHub와 Blacksmith의 초과 지출 차단](getting-started.ko.md#2-무료분을-다-쓰면-멈추도록-설정)을 확인하세요. 같은 저장소에 연결할 Mac은 한 대만 지정합니다. Apple Silicon의 Linux ARM64와 호스팅 x64에서 모두 실행 가능한 작업에 아래 한 줄을 사용하세요.

```yaml
runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}
```

GitHub가 저장소 변수 `MINIRUNNER`를 읽어 해당 라벨로 작업을 배정합니다. 별도 배정 작업은 없습니다. 변수가 없으면 `self-hosted`를 사용합니다. `runs-on: self-hosted`로 고정하면 같은 라벨을 가진 자체 호스팅 러너만 대상입니다. [기본 테스트 YAML](../examples/free-pool.yml) · [GitHub 라벨과 대기열](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#routing-precedence-for-self-hosted-runners)

## Mac이 꺼지면 어떻게 되나요?

| 상황 | 새로 시작하는 작업 |
| --- | --- |
| Mac에 빈자리가 있음 | `self-hosted`로 배정합니다. 같은 라벨을 가진 다른 러너도 받을 수 있습니다. |
| Mac 두 자리를 모두 사용 중 | 한도와 대기열을 확인해 GitHub, Blacksmith 순으로 시도합니다. 둘 다 쓸 수 없으면 자체 호스팅 대기열에 둡니다. |
| 기본 설정에서 전원을 끔 | 정상 종료 때 `self-hosted`로 되돌리려고 합니다. 강제 종료나 절전 후에는 마지막 값이 남을 수 있습니다. |
| [Worker](../cloudflare/standby/README.md) 배포 후 **오프라인 전환 → 신호 켜기** | 종료 신호를 받거나 90초 넘게 신호가 없으면 Worker가 다음 검사에서 외부 러너를 검토합니다. 둘 다 검증할 수 없으면 `self-hosted`로 되돌립니다. |
| **일시정지**하고 GitHub에 `paused`가 게시됨 | Worker도 배정을 멈춥니다. 다시 시작하면 Mac이 신호와 라벨을 갱신합니다. |

Cloudflare 없이 GitHub로만 전환해도 된다면 [GitHub 자동 배정](getting-started.ko.md#github-자동-배정)도 가능합니다. 이 경우 별도 배정 작업을 추가해야 하며 배정과 빌드 모두 비용이 발생할 수 있습니다.

**전환 시점의 예** · 오후 2시에 마지막 신호를 보낸 직후 Mac이 꺼졌다고 가정해 보세요. 2시 1분에는 신호가 아직 유효합니다. 2시 2분 검사에서 GitHub가 사용 가능하면 `ubuntu-latest`로 바뀝니다. 이후 새 작업이 새 값을 읽습니다. 2시 1분에 이미 Mac으로 배정된 작업의 라벨은 유지됩니다.

- 신호는 약 30초마다, Worker 검사는 1분마다 이뤄집니다. 갑자기 꺼진 뒤에는 **마지막 신호로부터 보통 90~150초**가 걸립니다. 실행 지연과 API 장애가 생기면 더 늦어지거나 마지막 값이 남습니다.
- 동시에 시작하는 작업은 같은 변수를 읽을 수 있습니다. 개별 슬롯 예약, 이미 대기 중인 작업의 이동, 실행 중 끊긴 작업의 재시작은 지원하지 않습니다.
- GitHub는 조직 전체의 Actions 차단 예산과 월 사용액을 확인합니다. Mac은 Blacksmith CLI를 사용하고, Worker의 Blacksmith 연동은 별도 토큰을 사용하는 **실험 기능**입니다. 한도나 응답을 확인할 수 없는 서비스는 제외합니다. 사용량 집계 지연과 동시 실행이 있어 청구액을 보장할 수 없습니다.
- **대기 중인 작업을 옮기려면** 먼저 저장소 **Settings → Secrets and variables → Actions → Variables**에서 새 라벨을 확인합니다. 기존 실행 상태와 중복 실행 위험을 확인한 뒤 필요할 때만 대기 중인 실행을 취소하고 새 실행을 시작하세요.

![러너 우선순위의 오프라인 전환 설정](screenshots/pool-ko.png)

## 관리자가 한 번만 준비할 것

1. **자동 분산 → 조직 → 무료 러너 풀 → 기존 앱 · 고급 설정 → 팀에서 등록한 앱 사용**에서 조직 이름을 입력하고 앱 주소가 비어 있는 상태에서 **관리자용 앱 등록**을 누릅니다. 터미널에서는 `minirunner team --org acme`가 같은 [권한을 미리 채운 등록 링크](https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-using-url-parameters)를 출력합니다. `acme`는 자신의 조직 이름으로 바꾸세요.
2. GitHub에서 소유자와 고유한 앱 이름을 확인합니다. **Enable Device Flow**를 켜고 **Expire user authorization tokens**를 유지합니다. 기기 인증만 사용하므로 웹훅과 설치 시 OAuth 요청은 끕니다. 한 조직에서 쓸 때는 **Only on this account**로 두세요.
3. 아래 권한만 확인한 뒤 생성합니다. **Install App**에서 대상 조직과 **Only select repositories**를 골라 설치합니다. 앱 권한을 변경했다면 설치 대상에서 변경 사항도 승인하세요.
4. 앱 설정에서 **Client ID**와 앱 주소의 마지막 이름을 확인합니다. 조직 전용 앱은 `앱이름@Client ID` 형태로 공유하세요. 예를 들어 `acme-ci@Iv1.0123456789abcdef`입니다. 다른 조직도 설치할 수 있도록 공개한 앱은 `https://github.com/apps/acme-ci`만 전달하면 됩니다. **Client secret, 개인 키, 토큰은 공유하지 마세요.** [GitHub 앱 공유](https://docs.github.com/en/apps/sharing-github-apps/sharing-your-github-app)
5. Mac 전원이 꺼져도 전환하려면 [Cloudflare Worker 설정](../cloudflare/standby/README.md)을 한 번 진행합니다. Mac만 사용할 때는 배포할 필요가 없습니다.

| 범위 | 권한 | 용도 |
| --- | --- | --- |
| Repository | Administration 읽기·쓰기 | 작업별 러너 등록과 정리 |
| Repository | Actions 읽기, Metadata 읽기 | 대기열과 비공개 저장소 확인 |
| Repository | Variables 읽기·쓰기 | `MINIRUNNER`와 선택형 `MINIRUNNER_MAC` 갱신 |
| Organization | Administration 읽기 | Actions 예산과 사용량 확인 |

### 터미널과 조직용 배포판

첫 연결과 확인은 다음과 같습니다. 이미 연결했다면 앱에서 연결을 검토하세요.

```sh
minirunner connect --org acme --pool --app 'acme-ci@Iv1.0123456789abcdef'
minirunner status
```

`connect`는 첫 터미널에서 감독 프로세스를 계속 실행합니다. `status`는 다른 터미널에서 실행하세요. 앱 번들의 실행 파일은 `/Applications/MiniRunner.app/Contents/MacOS/minirunner`입니다.

조직명과 앱 이름까지 채워 배포하려면 프로젝트 루트에서 다음처럼 빌드하세요. 공유 범위는 **조직명 / 앱 이름 / 공개 Client ID**로 제한됩니다. 서명과 공증은 [빌드 안내](operations.ko.md#빌드)를 따르세요.

```sh
MINIRUNNER_POOL_APP='acme/acme-ci@Iv1.0123456789abcdef' bash scripts/package-macos.sh
```

위와 같이 빌드한 경우 첫 연결에 `minirunner connect --shared`를 사용하면 지정한 조직 앱이 선택됩니다. 옵션 없는 `minirunner connect`는 새 연결에 비공개 앱 생성을 제안하고, 이미 저장한 연결은 그대로 사용합니다.

이미 설치된 앱을 여러 Mac에 연결할 때는 저장소마다 라벨을 게시하는 Mac을 한 대로 제한하세요. 조직 전체에 단일 설치를 공유하면 각 관리자가 볼 수 있는 저장소 목록이 달라질 수 있으므로 마지막 확인 단계에서 반드시 검토하세요.
