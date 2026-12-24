# 신뢰하는 운영자의 공개 GitHub 앱으로 연결하기

처음 사용자에게 설치 파일을 나눠 줄 때는 [운영 방식 선택 안내](getting-started.ko.md#github-등록)을 권장합니다. 등록 양식이 자동으로 채워지며 배포자가 GitHub 앱을 만들 필요가 없습니다. [한 장 안내서](../output/pdf/MiniRunner-Modes.ko.pdf)

**공개 앱을 선택하면** 배포자가 한 번 만든 앱을 다른 개인이나 조직에도 설치할 수 있습니다. 저장소는 비공개로 유지되지만 운영자가 설치 범위 내의 러너를 관리하고 변수를 쓸 수 있습니다. GitHub에서 허용한 전체 범위에 대해 운영자를 신뢰할 때만 진행하세요.

[배포자가 처음 한 번 할 일](#배포자가-처음-한-번-할-일) · [조직 전용 비공개 앱](quick-connect.ko.md) · [기존 연결 바꾸기](getting-started.ko.md#기존-연결-바꾸기)

## 설치 파일을 받은 사람

Apple Silicon Mac과 관리 권한이 있는 비공개 저장소가 필요합니다. 조직에서 앱을 설치하려면 소유자의 승인이 필요할 수 있습니다. 아래 계정과 저장소 이름은 예시입니다.

1. **Mac 준비** · DMG에서 MiniRunner를 응용 프로그램 폴더로 옮겨 실행합니다. **이 Mac**에서 Colima, OrbStack 또는 Docker Desktop을 확인하고 **GitHub 연결로 계속**을 누릅니다.
2. **자동 분산 → 기존 앱 · 고급 설정 → 공개 앱 링크로 연결**을 누릅니다. 앱 이름이 표시되면 배포자와 일치하는지 확인하고 **GitHub로 로그인**을 누르세요. 주소 입력란이 보이면 배포자가 준 `https://github.com/apps/앱이름`을 붙여 넣으세요. **코드 복사 후 GitHub 열기**로 [GitHub 기기 인증](https://github.com/login/device)을 열고 앱 이름과 배포자를 확인한 뒤 승인합니다. 기기 코드를 다른 사람에게 보내지 마세요.
3. **계정에 앱 설치** · 계정이 이미 보이면 건너뜁니다. **GitHub에서 앱 설치**를 눌러 개인 계정 또는 조직을 고르고 **Only select repositories**에서 신뢰하는 비공개 저장소만 선택합니다. 조직에 승인 요청을 보냈다면 승인 후 돌아와 **설치 다시 확인**을 누릅니다. [GitHub 앱 설치 안내](https://docs.github.com/en/apps/using-github-apps/installing-a-github-app-from-a-third-party)
4. **이 Mac에서 쓸 저장소 선택** · 계정이 하나면 바로 저장소가 나옵니다. 여러 개면 하나를 고르세요. 이 Mac에 연결할 저장소를 선택하고 **저장소 확인 → 키체인에 저장하고 시작**을 누릅니다. 한 번에 한 계정의 여러 저장소를 연결할 수 있습니다.
5. **첫 실행** · **워크플로 → 첫 실행**에서 저장소를 고르고 **복사하고 GitHub 편집기 열기**를 누릅니다. YAML을 검토하고 커밋한 뒤 **최근 실행 확인**으로 결과를 봅니다. [테스트 절차](getting-started.ko.md#첫-실행)

| 앱이 미리 지정된 경우 | 처음 계정에 설치하는 경우 |
| --- | --- |
| ![앱 이름과 GitHub 로그인 버튼](screenshots/github-public-ko.png) | ![앱 설치 및 설치 다시 확인 버튼](screenshots/github-install-ko.png) |

| 로그인한 사용자의 계정 선택 | 이 Mac에 연결할 저장소 선택 |
| --- | --- |
| ![개인 계정과 조직 목록](screenshots/github-accounts-ko.png) | ![비공개 저장소 두 개를 선택한 예](screenshots/github-select-ko.png) |

**저장소가 보이지 않을 때** · GitHub에서 앱이 설치된 계정과 로그인한 계정, 저장소 관리 권한, **Only select repositories** 목록을 확인하고 새로고침하세요. 공개·내부 공개·보관·비활성 저장소는 제외됩니다. 앱이 일시 중지됐거나 설치 권한이 달라진 경우 조직 소유자가 먼저 확인해야 합니다. [설치 범위 변경](https://docs.github.com/en/apps/using-github-apps/reviewing-and-modifying-installed-github-apps)

**나중에 바꾸려면** · 일시정지하고 작업이 끝난 뒤 **저장소 → 운영 방식 및 저장소 변경 → 다시 로그인**으로 계정과 저장소를 다시 고릅니다. **선택한 저장소 확인**은 기존 선택만 검토합니다. 다른 관리자가 GitHub에 저장소를 추가해도 이 Mac의 실행 대상은 자동으로 늘어나지 않습니다.

## 어디서 실행되나요?

**개인 저장소**는 `runs-on: self-hosted`를 사용합니다. 이 Mac과 같은 라벨을 가진 다른 자체 호스팅 러너가 받을 수 있습니다.

**조직 저장소**는 기존 CI의 해당 작업에 아래 한 줄을 사용합니다. 이 Mac을 우선 사용합니다. 빈자리가 없으면 한도를 확인할 수 있는 GitHub와 Blacksmith 순으로 새 작업을 보냅니다.

```yaml
runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}
```

Mac과 가상 머신의 메모리가 충분하면 두 자리를 제안합니다. 조직은 [두 서비스의 초과 지출 차단](getting-started.ko.md#2-무료분을-다-쓰면-멈추도록-설정)을 먼저 확인하세요. 저장소마다 한 대의 Mac만 배정 값을 게시해야 합니다. 예산이나 권한을 확인할 수 없는 서비스는 건너뜁니다. 사용량 집계 시차와 동시 실행 때문에 청구액을 보장할 수 없습니다.

**Mac이 꺼졌을 때** · GitHub 앱 설치만으로 자동 전환되지 않습니다. 별도 [대기용 Worker](../cloudflare/standby/README.md)를 운영하는 경우에만 배포자와 해당 저장소 설정을 확인하고 **오프라인 전환**을 켜세요. Worker는 새 작업의 라벨을 갱신합니다. 이미 대기 중이거나 실행 중인 작업은 옮기지 않습니다. [전환 시점과 예외](quick-connect.ko.md#mac이-꺼지면-어떻게-되나요)

## 배포자가 처음 한 번 할 일

[공개 GitHub 앱](https://docs.github.com/en/apps/sharing-github-apps/sharing-your-github-app)은 다른 계정에 설치할 수 있습니다. Marketplace 등록과 별도 로그인 서버는 필요하지 않습니다.

1. 기본 설치 파일의 **GitHub** 단계에서 **자동 분산 → 기존 앱 · 고급 설정 → 공개 앱 링크로 연결 → 배포자용 공개 앱 등록**을 누르세요. 조직이 앱을 소유한다면 조직 이름을 쓰고, 개인 소유라면 비워 두세요. 이 선택은 다른 사용자가 설치할 계정을 제한하지 않습니다.
2. **GitHub에서 앱 등록**을 누릅니다. 개인 소유라면 [미리 채운 GitHub 등록 화면](https://github.com/settings/apps/new?name=MiniRunner&url=https%3A%2F%2Fgithub.com%2F&webhook_active=false&public=true&request_oauth_on_install=false&actions=read&administration=write&metadata=read&organization_administration=read&variables=write)을 바로 열어도 됩니다. 고유한 이름과 배포자가 관리하는 홈페이지 주소를 입력하세요.
3. **Any account**와 **Enable Device Flow**를 선택합니다. **Expire user authorization tokens**는 켜고 Webhook과 설치 시 OAuth 요청은 끕니다. 아래 권한을 확인하고 **Create GitHub App**을 누릅니다. [GitHub 등록 필드](https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-using-url-parameters) · [기기 인증](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app#using-the-device-flow-to-generate-a-user-access-token)
4. **Public page** 주소를 MiniRunner에 붙여 넣고 **공개 앱 확인**을 누릅니다. 공개 식별자와 권한이 일치하면 **앱 주소 복사**와 **배포 설정값 복사**를 사용할 수 있습니다. 기기 인증 활성화 여부는 공개 API에서 알 수 없으므로 **로그인 테스트**로 먼저 시험하세요.
5. 처음에는 **범용 DMG와 앱 주소**를 함께 전달하면 됩니다. 다음 버전에서는 아래 방식으로 주소를 내장하면 사용자가 입력할 필요도 없습니다. 외부에 설치 파일을 배포할 때는 [Developer ID 서명과 공증](operations.ko.md#빌드)을 진행하세요.

| 주소를 받은 사용자의 화면 | 배포자가 한 번 쓰는 화면 |
| --- | --- |
| ![공유받은 공개 앱 주소 입력란](screenshots/github-link-ko.png) | ![배포자의 앱 소유 계정 선택과 공개 앱 확인](screenshots/github-publisher-ko.png) |

### 권한과 신뢰 범위

| 범위 | 설정 | 사용하는 기능 |
| --- | --- | --- |
| Repository · Administration | Read and write | 저장소별 일회용 러너 등록과 정리 |
| Repository · Actions, Metadata | Read-only | 작업 대기열과 저장소 확인 |
| Repository · Variables | Read and write | 조직 저장소의 러너 라벨과 선택형 상태 신호 갱신 |
| Organization · Administration | Read-only | 조직의 사용량과 예산 확인 |

**배포자를 신뢰할 수 있을 때만 설치하세요.** 저장소 Administration은 광범위한 권한입니다. GitHub 설치 범위는 앱 자체가 접근할 수 있는 대상을 정하고, Mac에서의 선택은 그중 이 Mac이 작업을 받을 대상을 정합니다. 공개 앱은 동일한 권한 구성을 사용하므로 개인 저장소에서도 Variables 권한이 표시될 수 있습니다. 최소 권한으로 로컬에서만 실행하려면 [개인용 앱 만들기](getting-started.ko.md#github-등록)를 선택할 수 있습니다.

로그인은 Mac에서 GitHub로 직접 진행합니다. [사용자 토큰](https://docs.github.com/en/rest/apps/installations#list-app-installations-accessible-to-the-user-access-token)에는 설치와 사용자 양쪽의 접근 범위가 적용됩니다. 인증 정보와 선택한 저장소의 ID는 macOS 키체인에 보관됩니다. **앱 개인 키, Client secret, 사용자 토큰을 DMG나 저장소 변수에 넣거나 공유하지 마세요.** 공개 앱 개인 키로 다른 설치의 권한까지 발급할 수 있습니다. 별도 운영자가 필요하면 조직 전용 앱을 분리하세요.

### 앱 주소를 내장한 배포판

기본 [Release 워크플로](../.github/workflows/release-macos.yml)는 배포자 앱 정보를 포함하지 않습니다. 로컬에서 별도로 빌드할 때만 **배포 설정값 복사**로 얻은 `앱이름@공개ClientID`를 `MINIRUNNER_PUBLIC_APP` 값으로 사용할 수 있습니다. 사용자가 **공개 앱 링크로 연결**을 눌러야 이 값이 적용됩니다. `MINIRUNNER_POOL_APP`과 동시에 사용할 수 없습니다. 예전 `prompt` 옵션을 사용해도 시작 화면은 내 비공개 앱 생성입니다.

터미널에서도 동일한 등록 도우미를 사용할 수 있습니다. 아래 `acme-ci`는 실제 공개 앱 이름으로 교체하세요.

```sh
# 배포자 · 개인 또는 조직 소유 앱의 등록 페이지 주소 출력
minirunner public-app
minirunner public-app --org acme

# 배포자 · 앱 정보 확인이 성공한 경우에만 해당 앱으로 빌드
profile="$(minirunner public-app --check https://github.com/apps/acme-ci)" &&
  MINIRUNNER_PUBLIC_APP="$profile" bash scripts/package-macos.sh

# 사용자 · 위와 같이 빌드한 설치 파일에서 지정된 앱을 선택
minirunner connect --shared

# 사용자 · 앱 주소로 첫 연결
minirunner connect --public-app https://github.com/apps/acme-ci
```

DMG에서 설치한 실행 파일의 경로는 `/Applications/MiniRunner.app/Contents/MacOS/minirunner`입니다. `connect`는 확인 후 터미널에서 감독 프로세스를 실행합니다. 이후에는 `minirunner connect`로 저장된 연결을 사용합니다.
