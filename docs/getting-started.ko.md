# MiniRunner 처음 쓰기

[한 장 안내서](../output/pdf/MiniRunner-Modes.ko.pdf) · [고정 러너 등록](#고정-러너-등록) · [여러 저장소 공유](#여러-저장소에서-고정-러너-공유) · [수량 변경](#고정-러너-수-바꾸기) · [자동 분산 연결](#자동-분산-연결) · [운영 방식 바꾸기](#기존-연결-바꾸기) · [첫 실행](#첫-실행) · [배정 원리](#배정-원리) · [문제 해결](#문제-해결)

**워크플로**는 어떤 작업을 언제 실행할지 적은 파일이고, **러너**는 그 작업을 실행하는 프로그램입니다. GitHub가 작업을 배정하고 결과를 Actions에 표시합니다. MiniRunner가 등록을 처리하므로 직접 **New self-hosted runner**를 누르거나 토큰을 복사할 필요가 없습니다.

| 원하는 사용법 | GitHub 단계에서 선택 | 작업이 끝나면 |
| --- | --- | --- |
| 개인 계정의 저장소 한 곳 또는 여러 곳에서 러너 재사용 | **고정 러너 → 저장소별 등록** | 대기 작업에 따라 빈자리를 다른 저장소에 배정 가능 |
| 한 조직의 여러 저장소에서 같은 러너 사용 | **고정 러너 → 조직 러너 그룹** | 그룹의 어떤 저장소든 다음 작업을 보낼 수 있음 |
| 작업마다 일회용 러너를 사용 | **자동 분산 → 이 Mac만** | 일회용 러너와 작업 폴더 정리 |
| Mac과 GitHub·Blacksmith 무료분을 함께 사용 | **자동 분산 → 조직 → 무료 러너 풀** | 다음 작업에 적용할 라벨 갱신 |
| Mac이 꺼져도 GitHub에서 배정 | **자동 분산 → GitHub 자동 배정** | 별도 배정 작업 사용, 요금 발생 가능 |

이 가이드는 Apple Silicon Mac에서 Linux 컨테이너를 쓰는 간편 연결을 기준으로 합니다. 화면의 저장소 이름과 숫자는 예시입니다.

## Mac 준비

1. [설치 파일을 받거나 직접 빌드](../README.ko.md#시작하기)하세요. DMG를 열고 MiniRunner를 **응용 프로그램** 폴더로 옮긴 뒤 실행합니다.
2. **이 Mac**에서 Colima, OrbStack, Docker Desktop 중 **사용 가능**으로 표시된 환경 하나를 고르세요. 처음 설치할 때는 **Colima 설치 및 시작** 또는 **OrbStack → Homebrew 설치 확인**을 이용하세요. [OrbStack을 직접 다운로드](https://orbstack.dev/download)해도 됩니다. OrbStack은 설치한 뒤 앱을 한 번 여세요.
3. 필요하면 **다시 검사**를 누른 뒤 **GitHub 연결로 계속**을 선택합니다. 처음엔 추천 설정을 그대로 써도 됩니다.

![이 Mac에서 OrbStack이 사용 가능으로 표시되고 GitHub 연결로 계속 버튼이 있는 화면](screenshots/setup-orbstack-ko.png)

이미 고정 러너를 사용 중이라면 **일시정지** 후 모든 러너가 종료되면 **러너 운영 방식 → 실행 환경 변경**에서 바꾸세요. 실행 환경마다 등록과 볼륨이 따로 필요합니다. 잠깐 연결이 끊겼을 때는 같은 환경을 다시 연결하면 됩니다. [자동 재연결과 수동 복구](operations.ko.md#맥미니에서-docker-연결-확인)

## GitHub 등록

**고정 러너**와 **자동 분산** 중 한 가지를 고르세요. 새 설치에서는 고정 러너가 선택됩니다. 수는 다음 단계에서 1~8개 중 고를 수 있고 기본값은 2개입니다. 어느 쪽이든 신뢰하는 비공개 저장소만 연결하세요.

![고정 러너와 자동 분산을 선택하고 저장소 주소를 입력하는 화면](screenshots/github-fixed-ko.png)

### 고정 러너 등록

1. [GitHub CLI](https://cli.github.com/)가 없다면 설치하세요. Homebrew를 쓴다면 터미널에서 `brew install gh`를 실행합니다. `gh auth login --hostname github.com --web`으로 저장소 관리자 계정에 로그인합니다. 이미 로그인했다면 `gh auth status`로 계정을 확인하세요.
2. **고정 러너 → 저장소별 등록**에 `acme/private-web`처럼 저장소 이름이나 GitHub 주소를 입력합니다. **저장소 확인**은 관리자 권한과 비공개 여부만 확인합니다.
3. **확인 및 시작**에서 **고정 러너 수**를 고르세요. 처음에는 2개가 선택됩니다. 수를 바꾸면 Mac과 Docker의 메모리에 맞춰 러너당 메모리를 추천합니다. 직접 입력한 메모리 값은 유지됩니다.
4. 러너당 메모리와 합계를 확인하세요. 예를 들어 4개에 각 2GB를 배정하면 합계는 최대 8GB입니다. Docker 메모리를 넘는다는 안내가 뜨면 러너 수나 러너당 메모리를 줄여 보세요. 시작 버튼에는 선택한 수가 표시됩니다. 이 예에서는 **러너 4개로 시작**을 누르세요.
5. GitHub 저장소의 **Settings → Actions → Runners**를 열어 `mr-fixed-`로 시작하는 러너를 확인합니다. 처음에는 컨테이너 이미지를 내려받느라 시간이 걸릴 수 있습니다. 이제 [첫 실행](#첫-실행)으로 이동하세요.

![고정 러너 수 1~8개, 러너당 메모리와 합계, 인증 정보가 저장되는 위치를 확인하는 화면](screenshots/fixed-review-ko.png)

GitHub CLI가 [일시적인 등록 토큰](https://docs.github.com/en/rest/actions/self-hosted-runners#create-a-registration-token-for-a-repository)을 요청합니다. MiniRunner는 이 토큰을 저장하지 않습니다. 등록을 마친 러너의 자격 증명은 각자 별도의 Docker 볼륨에 보관합니다. 별도 GitHub 앱이나 MiniRunner용 PAT는 필요 없습니다. [GitHub CLI](https://cli.github.com/manual/gh_auth_login)는 자체 로그인 정보를 보관하므로 계정을 유지하세요.

**고정 러너는 작업 사이에 파일과 프로세스가 남을 수 있습니다.** 외부 기여자가 보낸 코드를 검토 없이 실행하지 마세요. 앱은 실행 중 약 1분마다 비공개 상태와 등록 정보를 확인합니다. 권한을 확인할 수 없으면 빈 러너를 멈추고 진행 중인 작업을 기다립니다. 저장소를 공개로 바꾸기 전에는 먼저 일시정지하고 GitHub에서 이 Mac에 등록한 러너가 모두 오프라인인지 확인한 뒤 등록을 해제하세요. 수를 줄이기 전에 사용하던 러너도 포함합니다. [GitHub 보안 권고](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners)

### 자동 분산 연결

**자동 분산**에서 간편 연결을 선택하면 **저장소를 소유한 개인 계정이나 조직에 전용 비공개 앱**이 생깁니다. 배포자가 GitHub 앱을 미리 만들거나 로그인 서버를 운영할 필요가 없습니다. 내가 쓰는 Mac과 동료가 쓰는 Mac에 같은 DMG를 설치해도 각자 별도 앱을 만들 수 있습니다. 한 저장소의 러너 배정은 한 대에서 관리하세요.

예를 들어 `acme/private-web`의 소유자가 회사 조직 `acme`라면 **조직**을 고릅니다. 내 개인 계정 소유라면 **개인**을 고르세요. 저장소에 GitHub Actions가 켜져 있고 워크플로 변경을 제출할 수 있는지 확인하세요.

### 1. MiniRunner에서 연결 시작

**자동 분산**에서 저장소 소유자를 고르세요. 조직이면 `acme` 또는 `https://github.com/acme`를 입력합니다. Mac 전용은 **이 Mac만**, 한 줄로 호스팅까지 연결하려면 **무료 러너 풀**을 고른 뒤 **GitHub 연결하기**를 누르세요. 앱 이름과 권한은 자동으로 채워집니다. PAT, 앱 ID, 개인 키를 입력할 필요가 없습니다.

![GitHub 연결 단계에서 개인과 이 Mac만을 고른 예시](screenshots/github-ko.png)

### 2. 브라우저에서 앱 생성과 설치 승인

1. 로그인한 GitHub 계정과 앱 소유자가 맞는지 확인하고 **Create GitHub App**을 누릅니다. MiniRunner가 [등록 양식](https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest)을 채워 둡니다.
2. [앱 설치 화면](https://docs.github.com/en/apps/using-github-apps/installing-your-own-github-app)에서 같은 개인 계정이나 조직을 고릅니다. **Only select repositories → Select repositories**에서 예시의 `acme/private-web`처럼 신뢰하는 **비공개 저장소만** 선택하세요. 전체 저장소에 접근하도록 설정하면 확인 단계에서 중단됩니다.
3. 아래 권한을 확인하고 **Install**을 누릅니다. 조직에서 설치 요청만 가능하면 [조직 소유자에게 승인](https://docs.github.com/en/organizations/managing-programmatic-access-to-your-organization/limiting-oauth-app-and-github-app-access-requests-and-installations)을 요청하세요. 승인 후 MiniRunner로 돌아옵니다.

설치 탭을 닫았다면 **설치 화면 열기**를 누르세요. 설치를 마쳤는데도 화면이 넘어가지 않으면 **설치 확인**을 누릅니다. 앱을 새로 만들 필요가 없습니다.

![비공개 앱 생성 후 보이는 설치 확인과 설치 화면 열기 버튼](screenshots/github-private-install-ko.png)

| 요청하는 권한 | 용도 |
| --- | --- |
| [Administration 읽기·쓰기](https://docs.github.com/en/rest/actions/self-hosted-runners#create-configuration-for-a-just-in-time-runner-for-a-repository) | 작업용 러너 등록과 정리. 관리 권한이 넓어 저장소 선택이 중요합니다. |
| Actions 읽기, Metadata 읽기 | 대기 작업, 실행 결과, 저장소 정보 확인 |
| [Variables 읽기·쓰기](https://docs.github.com/en/rest/actions/variables#update-a-repository-variable) | 조직의 **무료 러너 풀**은 다음 라벨 게시, **GitHub 자동 배정**은 여유 슬롯 게시 |
| [조직 Administration 읽기](https://docs.github.com/en/rest/billing/budgets#get-all-budgets-for-an-organization) | 조직의 **무료 러너 풀**에서 GitHub 예산과 사용량 확인 |

### 3. MiniRunner에서 확인하고 시작

**시작 전 확인**에서 저장소 전체 목록과 동시 작업 수, 작업당 메모리를 검토하세요. **키체인에 저장하고 시작**을 누르면 앱 개인 키를 macOS 키체인에 저장하고 대기열을 확인합니다. 저장소나 Actions 시크릿에 개인 키를 넣지 마세요.

**어떤 정보가 오가나요?** 이 Mac은 등록 중에만 `127.0.0.1`에서 최대 5분간 브라우저 응답을 기다립니다. GitHub가 보낸 일회용 코드를 이 Mac에서 GitHub API에 직접 제출해 키를 받습니다. 설치 ID와 소유자, 선택한 저장소, 승인 권한도 GitHub API로 다시 확인합니다. 기본 연결에는 MiniRunner 배포자 서버나 Cloudflare가 관여하지 않습니다.

최종 저장 전에는 새 키가 메모리에만 있습니다. 취소하면 GitHub에 만든 앱이나 설치는 남으므로 필요 없으면 GitHub에서 정리하세요. 실행 중에는 [GitHub 설치 토큰](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app)을 요청할 때 이 Mac에서 확인한 저장소 이름과 선택한 기능의 권한을 지정합니다. 한 번에 최대 500개 저장소를 지정할 수 있습니다. 앱 소유자는 GitHub에서 설치 범위를 변경할 수 있으므로 키와 Mac을 보호하세요.

앱이 설치됐는지 보려면 내 프로젝트 저장소의 **Settings**에서 **Integrations → [GitHub Apps](https://docs.github.com/en/apps/using-github-apps/reviewing-and-modifying-installed-github-apps)**를 여세요. 앱은 계속 설치돼 있고 **Settings → Actions → Runners**의 러너는 작업이 있을 때만 잠깐 보일 수 있습니다.

> 이 단계에서 기존 CI 파일은 바뀌지 않습니다. 이미 해당 라벨을 요청하는 작업이 있으면 Mac에서 실행될 수 있습니다. 신뢰할 수 없는 코드가 실행되는 저장소는 연결하지 마세요. [GitHub 자체 호스팅 러너 보안 안내](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners)

## 여러 저장소에서 고정 러너 공유

각 저장소의 워크플로에서 실행할 작업에 다음 한 줄을 넣습니다. GitHub 앱이나 Cloudflare를 설치할 필요가 없고 별도 배정 작업도 없습니다.

```yaml
runs-on: self-hosted
```

### 개인 계정 또는 저장소별 관리 권한이 있는 경우

1. `gh auth login`으로 각 저장소를 관리하고 Actions 대기열을 읽을 수 있는 계정에 로그인합니다.
2. **고정 러너 → 저장소별 등록**에서 `acme/web, acme/api, acme/mobile`을 입력하고 **저장소 확인**을 누르세요.
3. 목록과 이름을 확인하고 **이 Mac의 동시 실행 한도**를 2로 고르세요. 등록은 저장소별 2개씩 총 6개이며 이 중 동시에 최대 2개만 켭니다. GitHub에 일부 러너가 오프라인으로 나와도 정상입니다.
4. **저장소**에서 배정된 러너와 대기 중인 작업을 확인하세요. 각 행의 **워크플로**를 누르면 해당 저장소에 쓸 설정을 볼 수 있습니다.

![저장소 세 곳에 총 여섯 개 등록, 동시 실행 두 개로 설정](screenshots/fixed-repos-review-ko.png)

예를 들어 `web`에서 작업 하나가 실행 중이고 `api` 러너가 비어 있을 때 `mobile`에 요청이 들어오면 MiniRunner는 `api`의 빈 러너를 멈추고 `mobile`에 등록해 둔 러너를 켭니다. 실행 중인 `web` 작업은 계속됩니다. 저장소를 차례로 확인해 전환까지 시간이 걸릴 수 있습니다. 다른 자체 호스팅 러너도 라벨과 접근 조건이 맞으면 작업을 받을 수 있습니다.

### 조직에서 러너 두 개를 그대로 공유하는 경우

1. GitHub 조직의 **Settings → Actions → Runner groups**에서 그룹을 만들거나 기존 그룹을 엽니다. 이름은 예를 들어 `MiniRunner`로 지정합니다.
2. **Repository access → Selected repositories**에서 서로 신뢰하는 비공개 저장소만 고르고 공개 저장소 접근은 끄세요. 조직에서 직접 관리하는 그룹을 사용하세요. [GitHub 러너 그룹 설정](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/manage-access)
3. 조직 러너 관리 권한이 있는 계정으로 로그인합니다. GitHub CLI에 조직 권한이 부족하면 `gh auth refresh -h github.com -s admin:org`를 실행하고 조직 정책에 따라 승인을 받으세요.
4. 앱에서 **고정 러너 → 조직 러너 그룹**을 누르고 조직 이름 `acme`와 그룹 이름 `MiniRunner`를 입력하세요. **그룹 확인** 후 표시된 모든 저장소를 확인하고 러너 수를 2로 선택하세요.

![조직과 기존 러너 그룹을 지정하는 화면](screenshots/fixed-org-ko.png)

이 경우 GitHub 조직에 러너가 총 2개 등록됩니다. 여러 저장소가 같은 러너를 사용해 이전 작업의 파일이나 인증 정보가 남을 수 있습니다. 별도의 대기열 조회 없이 GitHub가 직접 작업을 배정합니다. 그룹을 사용할 수 없는 조직이라면 **저장소별 등록**을 이용하세요.

### 저장소를 추가하거나 빼기

먼저 **일시정지**한 뒤 모든 러너가 종료될 때까지 기다리세요. 저장소별 등록은 **러너 운영 방식 → 연결 변경**에서 목록을 편집합니다. 조직 그룹은 GitHub에서 먼저 허용 목록을 바꾸고 앱에서 같은 그룹을 다시 확인합니다. MiniRunner가 GitHub의 그룹 설정을 변경하지는 않습니다. 저장 후 **다시 시작**을 누르세요.

승인된 저장소 ID나 그룹에 변화가 감지되면 새 작업을 받지 않습니다. 한도 변경만으로는 바뀐 저장소를 승인할 수 없습니다. 추가로 승인할 때는 반드시 목록 전체를 검토하세요. [명령줄 사용과 복구 방법](operations.ko.md#여러-저장소-공유)

## 고정 러너 수 바꾸기

1. **일시정지**를 누르세요. 진행 중인 작업이 끝나고 러너가 모두 종료될 때까지 기다립니다.
2. **러너 운영 방식 → 러너 수 변경**을 여세요. 기존 저장소의 권한을 다시 확인한 뒤 현재 수와 메모리 설정이 표시됩니다.
3. 새 수와 러너당 메모리를 확인하고 저장하세요. 예를 들어 3개를 고르면 **러너 3개 설정 저장**이 표시됩니다. 저장한 뒤 **다시 시작**을 누르세요. `runs-on: self-hosted`는 그대로 쓰면 됩니다.

![일시정지한 상태에서 러너 수 변경과 연결 변경 버튼이 보이는 화면](screenshots/fixed-active-ko.png)

**3개에서 1개로 줄이면** 첫 번째 러너를 사용하고 나머지 두 등록과 인증 볼륨은 보관합니다. GitHub에는 두 러너가 오프라인으로 보일 수 있습니다. 같은 저장소와 실행 환경에서 3개로 되돌리면 유효한 등록을 다시 사용합니다. 여기서 5개로 늘리면 2개만 새로 등록합니다.

터미널에서는 일시정지하고 러너가 종료된 뒤 `minirunner connect --fixed acme/private-web --count 3`처럼 입력하세요. 저장소 이름은 실제 연결한 이름으로 바꾸세요. `--count`를 생략하면 처음에는 2개, 이후에는 기존 수를 유지합니다. 등록 도중 중단되면 같은 설정으로 다시 시도하세요.

## 기존 연결 바꾸기

이미 연결한 Mac은 업데이트 후에도 기존 연결을 사용합니다. 저장소의 자체 호스팅 작업을 잠시 멈추고 실행 중인 작업이 끝날 때까지 기다리세요. 무료 러너 풀을 쓴다면 `MINIRUNNER` 값이 `self-hosted`로 돌아왔는지 확인합니다.

1. **일시정지**를 누른 뒤 진행 중인 작업과 러너가 모두 종료될 때까지 기다립니다.
2. 고정 모드는 **러너 운영 방식 → 연결 변경**, 자동 분산은 **저장소 → 운영 방식 및 저장소 변경**을 여세요. GitHub 단계에서 바꿀 방식을 선택하세요.
3. 새 설정을 저장한 뒤 **워크플로 → 기존 CI**에서 `runs-on`을 확인하세요. 기존 파일은 자동으로 바뀌지 않습니다. 일시정지 중이면 **다시 시작**을 누르세요.

고정 모드에서 전환해도 등록과 Docker 볼륨은 삭제하지 않습니다. 같은 저장소와 실행 환경으로 돌아오면 재사용합니다. [14일 넘게 연결이 끊기면 GitHub가 등록을 삭제](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners)할 수 있습니다. 이때는 등록 절차를 다시 진행하세요. 자동 분산의 앱 권한과 인증 정보도 자동 삭제되지 않습니다. [등록 해제와 저장 위치](operations.ko.md#고정-러너-관리)

- **자동 분산에서 저장소만 변경**하려면 **저장소 → 운영 방식 및 저장소 변경 → GitHub에서 저장소 관리**에서 선택을 바꾸고 **선택한 저장소 확인**을 누르세요.
- **공유 앱에서 내 앱으로 전환**하려면 **저장소 → 운영 방식 및 저장소 변경**의 GitHub 단계에서 **내 비공개 앱으로 전환**을 누른 뒤 위 절차를 따르세요. 새 설정을 저장하기 전에는 기존 연결이 유지됩니다. 별도로 쓰던 오프라인 전환은 새 설치에 맞게 다시 설정하세요.
- **이전 권한 정리**는 GitHub에서 합니다. 새 연결을 확인한 뒤 더 이상 필요 없는 [개인 로그인 승인](https://docs.github.com/en/apps/using-github-apps/reviewing-and-revoking-authorization-of-github-apps)은 **Authorized GitHub Apps → Revoke**로 해제합니다. 앱 자체의 접근 범위는 계정이나 조직의 [설치 설정](https://docs.github.com/en/apps/using-github-apps/reviewing-and-modifying-installed-github-apps)에서 저장소를 제외하거나 **Uninstall**로 끊습니다. 같은 설치를 사용하는 다른 팀원이 있는지 먼저 확인하세요.

다른 연결 방식은 **기존 앱 · 고급 설정**에서 선택합니다. [팀에서 등록한 앱 사용](quick-connect.ko.md)은 조직이 등록한 앱에 로그인합니다. [공개 앱 링크로 연결](public-app.ko.md)은 타인이 운영하는 앱을 허용합니다. 운영자는 이 Mac에서 고른 목록과 관계없이 GitHub에서 그 앱에 허용한 모든 저장소에 관리 권한을 행사할 수 있습니다.

## 첫 실행

1. **워크플로 → 첫 실행**에서 **내 프로젝트 저장소**가 선택됐는지 확인합니다. **복사하고 GitHub 편집기 열기**를 누르세요.
2. 파일 경로가 `.github/workflows/minirunner.yml`인지 확인합니다. 편집기가 비어 있으면 붙여 넣으세요. **Commit changes**로 저장하거나, 보호된 브랜치에서는 변경 요청(PR)을 거쳐 기본 브랜치에 병합합니다.
3. 이 파일을 추가하거나 수정한 커밋을 푸시하면 테스트가 시작됩니다. **Actions → MiniRunner check**에서 실행을 열고 **check → Identify the runner** 로그를 확인하세요. MiniRunner의 **최근 실행 확인**에서도 해당 실행으로 이동할 수 있습니다.

![워크플로 첫 실행 화면의 테스트 파일 경로와 GitHub 편집기, 최근 실행 확인 버튼](screenshots/router-ko.png)

```text
Running on mr-1234-5678 (Linux / ARM64)
```

러너 이름의 숫자는 매번 달라집니다. Mac 안에서 Linux 컨테이너가 실행되므로 `Linux`가 정상입니다. 이 테스트는 저장소 코드를 내려받지 않고 러너 정보만 출력합니다. 다시 해보려면 **Actions → MiniRunner check → Run workflow**를 누르세요. [수동 실행](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow)에는 기본 브랜치의 워크플로 파일과 저장소 쓰기 권한이 필요합니다.

<details>
<summary>편집기를 직접 열어 붙여 넣을 때 쓰는 Mac 전용 테스트 파일</summary>

고정 모드 예시입니다. 자동 분산이나 다른 라벨을 선택했다면 **YAML 복사**로 생성된 내용을 사용하세요.

```yaml
name: MiniRunner check

on:
  push:
    paths: ['.github/workflows/minirunner.yml']
  workflow_dispatch:

permissions: {}

jobs:
  check:
    if: github.event.repository.private
    runs-on: self-hosted
    timeout-minutes: 5
    steps:
      - name: Identify the runner
        run: echo "Running on $RUNNER_NAME ($RUNNER_OS / $RUNNER_ARCH)"
```

</details>

## 배정 원리

**라우팅**은 작업을 실행할 곳을 정하는 일입니다. GitHub는 워크플로에 있는 각 작업(`job`)의 `runs-on` 값에 맞는 러너를 찾습니다. 예를 들어 같은 워크플로 안에서도 테스트는 Mac에서, 배포는 GitHub에서 실행할 수 있습니다.

### 고정 러너

예를 들어 기본값인 2개로 설정하고 독립적인 작업 3개가 동시에 들어오면, GitHub는 `runs-on: self-hosted`에 맞는 빈 러너를 찾습니다. 이 Mac의 두 러너만 사용 가능하다면 두 작업이 시작되고, 나머지 한 작업은 먼저 빈 러너로 배정됩니다. CPU나 메모리가 부족하면 동시에 실행하는 수가 줄어들 수 있습니다.

저장소가 다른 자체 호스팅 러너도 사용할 수 있다면 그쪽에도 배정될 수 있습니다. Mac이 꺼져 있고 조건에 맞는 다른 러너가 없으면 대기합니다. [GitHub는 24시간 넘게 대기한 작업을 실패 처리](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#routing-precedence-for-self-hosted-runners)합니다.

### 이 Mac만

`runs-on: minirunner-linux`가 붙은 작업이 GitHub에서 기다립니다. MiniRunner는 연결한 저장소를 기본 약 10초마다 한 곳씩 돌아가며 확인합니다. Mac에 자리가 있으면 해당 저장소에 일회용 러너를 등록하고 Linux 컨테이너를 시작합니다. GitHub가 작업을 전달하고, 작업이 끝나면 MiniRunner가 러너와 작업 폴더를 정리합니다. 저장소별 캐시는 다음 작업에 다시 쓸 수 있습니다.

**여유 슬롯 2개**는 지금 작업을 2개 더 받을 수 있다는 뜻입니다. 동시 작업 한도를 4개로 정했어도 CPU 부하, 메모리, 디스크 여유와 이미 시작한 러너 수에 따라 달라집니다. 여러 저장소가 한 Mac의 한도를 나눠 씁니다.

### 무료 러너 풀

**한 줄로 조직의 외부 무료분까지 쓰려면 이 방식을 고르세요.** Mac이 다음 작업을 어디로 보낼지 정해 저장소의 `MINIRUNNER` 변수에 러너 라벨 하나를 씁니다. GitHub가 [`runs-on`에서 이 값을 읽을 때](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#context-availability) 바로 실행 위치가 결정됩니다. 배정용 `route` 작업은 필요 없습니다. Mac이 켜져 있을 때는 서버도 필요 없습니다.

```yaml
runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}
```

**`runs-on: self-hosted`만 쓰면 어떻게 되나요?** [GitHub는 지정된 라벨을 모두 가진 러너](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#routing-precedence-for-self-hosted-runners)를 찾습니다. 이 모드에서는 MiniRunner도 이 작업을 받습니다. Mac이 바쁘면 기다리며, 같은 라벨을 가진 다른 자체 호스팅 러너도 받을 수 있습니다. GitHub와 Blacksmith까지 사용하려면 위의 한 줄을 쓰세요.

#### 1. 조직 저장소 연결

- **처음이라면** [GitHub 등록](#github-등록)에서 **조직 → 무료 러너 풀 → GitHub 연결하기**를 누르세요. 기본은 **동시 작업 2개**입니다. Mac과 가상 머신의 가용 메모리에서 여유분 1GB를 빼고 6GB가 남으면 3GB씩 두 자리를 권장합니다. 더 적으면 한 자리를 제안합니다. 기존 사용자가 정한 한도는 유지합니다.
- **이미 연결했다면** 일시정지하고 러너가 모두 종료되면 **러너 우선순위 → 무료 러너 풀 설정 → GitHub 앱 설정 열기**로 이동하세요. GitHub 앱의 **Permissions & events**에서 저장소 **Variables → Read and write**, 조직 **Administration → Read-only**를 승인한 뒤 **선택한 저장소 확인 → 키체인에 저장하고 시작**을 누르고 재개하세요.
- **개인 계정**에서 무료 러너 풀을 선택하면 `runs-on: self-hosted`로 로컬 작업만 받습니다. 이 모드의 호스팅 한도 조회는 조직 소유 GitHub 앱 전용입니다.

![조직 acme와 무료 러너 풀을 선택하고 GitHub에서 저장소를 고르는 화면](screenshots/github-pool-ko.png)

#### 2. 무료분을 다 쓰면 멈추도록 설정

두 서비스는 각각 확인합니다. 한쪽을 설정하지 않아도 다른 쪽과 Mac은 쓸 수 있습니다. 조직 전체 설정이므로 다른 프로젝트에 미칠 영향도 먼저 확인하세요. MiniRunner는 한도를 읽기만 합니다.

| 서비스 | 관리자가 한 번 설정할 항목 |
| --- | --- |
| GitHub | 조직의 [Billing & licensing → Budgets and alerts](https://docs.github.com/en/billing/how-tos/set-up-budgets)에서 조직 전체의 **Actions** 제품 예산을 **$0**으로 두고 **Stop usage when budget limit is reached**를 켭니다. 알림 전용 예산은 건너뜁니다. |
| Blacksmith | [같은 조직에 Blacksmith를 설치](https://docs.blacksmith.sh/introduction/quickstart)하고 사용할 저장소를 허용합니다. [Settings → Spend limits](https://docs.blacksmith.sh/blacksmith-administration/spend-limits)에서 **GitHub Actions → $0 → Block new work**를 설정하세요. |

Blacksmith를 쓰려면 **MiniRunner를 실행하는 Mac 계정**에 [공식 CLI](https://docs.blacksmith.sh/blacksmith-cli/overview)를 설치하고 로그인하세요. 아래 `acme`는 본인 조직 이름으로 바꿉니다. 두 번째 명령은 한도 조회가 되는지 확인하는 용도입니다.

```sh
blacksmith auth login
blacksmith usage limits --group runners --format json --org acme
```

#### 3. 다음 실행 위치 확인

**러너 우선순위**에서 **다음 실행** 표시와 마지막 확인 시간을 보세요. GitHub에서 직접 보려면 프로젝트 저장소의 **Settings → Secrets and variables → Actions → Variables**에서 `MINIRUNNER`를 찾으세요. 이 변수는 한 대의 Mac만 관리해야 합니다. 같은 이름의 조직 변수나 기존 프로젝트 변수가 없는지 먼저 확인하세요.

![두 자리를 모두 사용 중인 Mac 대신 GitHub에 다음 실행 표시가 붙은 러너 우선순위 화면](screenshots/pool-ko.png)

| 지금 확인한 상태 | 다음에 시작하는 작업이 읽는 값 |
| --- | --- |
| Mac에 빈자리가 하나 이상 | `self-hosted` |
| Mac이 가득 차고 GitHub 무료분 사용 가능 | `ubuntu-latest` |
| Mac이 가득 차고 GitHub가 사용 중이거나 한도 확인 불가, Blacksmith 사용 가능 | `blacksmith-2vcpu-ubuntu-2404` |
| 두 서비스 모두 사용 중이거나 사용 가능 여부를 확인할 수 없음 | `self-hosted`로 대기 |

Mac은 연결된 저장소에서 대기 또는 실행 중인 호스팅 작업이 하나라도 보이면 해당 서비스를 잠시 건너뜁니다. **동시에 시작하는 작업은 같은 값을 볼 수 있습니다.** 예를 들어 빈자리 두 개에 작업 다섯 개가 동시에 `self-hosted`를 읽으면 두 개만 실행되고 세 개는 그대로 기다립니다. 이후 변수가 바뀌어도 이미 선택한 작업은 이동하지 않습니다. 한 워크플로의 병렬 작업을 처음부터 나눠 보내려면 별도의 [GitHub 자동 배정](#github-자동-배정)을 쓰세요.

#### 4. 내 CI에 한 줄 적용

**워크플로 → 기존 CI → runs-on 복사**를 누르고 대상 작업의 `runs-on`만 바꿉니다. 예전 `route`만을 위한 `needs`와 `matrix` 참조는 지우고 다른 의존성과 빌드 단계는 유지하세요. 더 이상 쓰는 작업이 없으면 `route` 작업도 삭제합니다. Linux ARM64와 x64 양쪽에서 테스트가 동작하는지 확인하세요. [한 작업으로 실행하는 전체 예제](../examples/free-pool.yml)를 먼저 써 봐도 됩니다.

![워크플로의 기존 CI 탭에 표시된 runs-on 한 줄과 복사 버튼](screenshots/pool-ci-ko.png)

> **한도와 장애 시 동작** · 한도는 약 1분마다 조회합니다. 한도 정보가 2분을 넘거나 전체 대기열을 최근 60초 안에 확인하지 못하면 새 호스팅 배정을 보류합니다. 제공사의 사용량 반영은 늦을 수 있고 이미 배정한 작업이 차단돼 실패할 수도 있습니다. 러너 외의 저장소·캐시 요금 등은 별도입니다. [한도 계산과 중단 절차](operations.ko.md#무료-러너-풀)를 확인하세요.
>
#### Mac이 꺼져도 전환하려면

[관리자가 Cloudflare Worker를 배포](../cloudflare/standby/README.md)하고 **러너 우선순위 → 오프라인 전환 → 신호 켜기**를 선택하세요. 기본값은 꺼짐입니다. 마지막 신호가 90초를 넘거나 정상 종료 신호가 도착하면 Worker가 1분 주기로 한도와 대기열을 확인합니다. [실제 배정 시점과 예외](quick-connect.ko.md#mac이-꺼지면-어떻게-되나요)를 참고하세요.

> **중단하려면** 먼저 일시정지하고 `MINIRUNNER`가 `self-hosted`로 돌아온 것을 확인한 뒤 앱 권한을 변경하세요. Mac 강제 종료, 절전 또는 통신 장애가 생기면 마지막 값이 남습니다. 이때 GitHub의 저장소 변수를 직접 `self-hosted`로 바꾸고 새 실행에서 확인하세요.

### GitHub 자동 배정

자동 배정용 워크플로에서는 실제 빌드에 앞서 GitHub의 작은 러너(`ubuntu-slim`)가 `route` 작업을 실행합니다. 이 작업은 Mac이 저장소에 게시한 변수 `MINIRUNNER_CAPACITY`를 읽어 [빌드에 쓸 라벨을 결정](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#context-availability)합니다.

```mermaid
flowchart TD
    A["GitHub에서 route 실행"] --> B{"변수 형식과 라벨이 유효한가?"}
    B -->|아니요| C["배정 중단 · 설정 확인"]
    B -->|예| D{"오프라인이거나 90초 초과?"}
    D -->|예| E["전부 GitHub에서 실행"]
    D -->|아니요| F["여유 슬롯만큼 Mac에 먼저 배정"]
    F --> G["남은 작업은 GitHub에서 실행"]
```

**독립적인 테스트 5개를 한 번에 배정한다면** 아래처럼 달라집니다. 표는 빌드와 테스트만 세며, 자동 배정의 `route` 작업은 별도로 한 번 실행됩니다.

| 배정 시점의 상태 | 이 Mac만 | GitHub 자동 배정 |
| --- | --- | --- |
| 여유 슬롯 5개 | Mac 5개 | Mac 5개 |
| 여유 슬롯 2개 | Mac 2개, 3개 대기 | Mac 2개, GitHub 3개 |
| 여유 슬롯 0개 또는 일시정지 반영 | 5개 대기 | GitHub 5개 |
| 오프라인 표시 또는 마지막 갱신 후 90초 초과 | 5개 대기 | GitHub 5개 |
| 변수 누락, 형식 오류, 라벨 불일치 | 변수와 무관하게 Mac 사용 | 배정 중단 |

- **갑자기 꺼지면** 마지막 정보가 잠시 유효할 수 있습니다. 값이 같아도 약 30초마다 갱신을 시도합니다. 이미 Mac 라벨로 대기 중인 작업은 호스팅 러너로 자동 이전되지 않으며 [24시간 넘게 대기하면 실패](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#routing-precedence-for-self-hosted-runners)합니다.
- **동시에 여러 워크플로가 시작되면** 같은 여유 슬롯을 볼 수 있습니다. 실제 Mac 한도를 넘는 작업은 기다립니다. 여러 저장소가 슬롯을 미리 예약해야 하면 [고급 하이브리드 배정](operations.ko.md#라우팅)을 참고하세요.
- **비용**은 배정 작업과 `ubuntu-latest` 빌드 모두에서 생길 수 있습니다. Mac이 일시정지돼 있어도 자동 배정은 동작합니다. 자체 지출 한도는 없으므로 [GitHub Actions 요금](https://docs.github.com/en/billing/concepts/product-billing/github-actions)을 확인하세요.

## 자동 배정 켜기

처음 연결할 때 **GitHub 자동 배정**을 골랐다면 [게시 확인](#게시-확인)부터 진행하세요. 이 Mac만 또는 무료 러너 풀을 쓰면 이 절을 건너뛰세요.

### 이미 연결한 앱에서 변경

1. MiniRunner에서 **일시정지**하고 실행 중인 작업이 끝나면 **러너 우선순위 → GitHub 자동 배정 설정 → GitHub 앱 설정 열기**로 이동합니다.
2. GitHub에서 해당 앱의 [Permissions & events → Repository permissions](https://docs.github.com/en/apps/maintaining-github-apps/modifying-a-github-app-registration)에서 **Variables → Read and write**로 변경하고 저장하세요. 설치 계정에서 [새 권한을 승인](https://docs.github.com/en/apps/using-github-apps/approving-updated-permissions-for-a-github-app)합니다.
3. MiniRunner에서 **선택한 저장소 확인 → 키체인에 저장하고 시작**을 누르고 실행을 재개하세요.

### 게시 확인

**개요**에서 GitHub에 게시한 여유 슬롯과 갱신 시간을 확인하세요. 저장소의 [Settings → Secrets and variables → Actions → Variables](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/use-variables)에도 `MINIRUNNER_CAPACITY`가 생깁니다. MiniRunner가 자동으로 관리하므로 직접 입력할 필요가 없습니다.

**첫 실행으로 배정 시험하기** · **워크플로 → 첫 실행 → YAML 복사**로 자동 배정용 `minirunner.yml`을 저장하세요. Mac 전용으로 만든 테스트가 이미 있으면 그 내용을 교체합니다. 기본 브랜치에서 **Actions → MiniRunner check → Run workflow**를 열고 작업 수(`job_count`, 1~256)를 고르세요. 여유 슬롯이 2개일 때 작업 5개를 요청하면 `route` 로그에 `2 on this Mac, 3 on GitHub.`가 표시됩니다. 이 테스트도 호스팅 비용이 발생할 수 있습니다.

## 기존 CI 연결

설치한 저장소의 기존 `runs-on: ubuntu-latest`는 계속 GitHub에서 실행됩니다. **실행 위치를 바꿀 작업만** 아래 방식 중 하나로 수정하세요.

### 무료 러너 풀을 쓰려면

[한 줄 적용](#4-내-ci에-한-줄-적용)을 따르세요. 아래의 `route` 예시는 **GitHub 자동 배정** 전용입니다.

### Mac에서만 실행하려면

**고정 러너**는 `runs-on: self-hosted`를 사용합니다. 아래는 **자동 분산 → 이 Mac만**의 예입니다.

기존 작업의 `runs-on` 한 줄을 바꾸세요. 기존 실행 조건과 빌드 단계는 그대로 둡니다. 사용자 지정 라벨은 **워크플로 → 기존 CI → runs-on 복사**에서 가져옵니다.

```yaml
runs-on: minirunner-linux
```

### Mac이 바쁠 때 GitHub도 사용하려면

1. [자동 배정을 켜고](#자동-배정-켜기) 여유 슬롯이 게시됐는지 확인하세요.
2. **워크플로 → 기존 CI**에서 [배정 파일](../.github/workflows/choose-runner.yml)을 내 프로젝트의 `.github/workflows/choose-runner.yml`로 커밋하세요. 다른 라벨을 쓰면 앱에서 생성한 버전을 사용하세요.
3. 기존 워크플로의 `jobs` 아래에 `route`를 추가하고, 원하는 작업에 `needs`와 `runs-on`을 반영합니다. 기존에 `needs: lint`가 있다면 `needs: [lint, route]`로 합치세요. 아래의 `steps` 자리에는 기존 빌드 단계를 유지합니다.

```yaml
jobs:
  route:
    uses: ./.github/workflows/choose-runner.yml
  build:
    needs: route
    runs-on: ${{ needs.route.outputs.runner }}
    steps:
      - run: echo "Running on $RUNNER_NAME"
```

[단일 작업 전체 예제](../examples/github-auto.yml) · [병렬 작업 전체 예제](../examples/github-auto-matrix.yml)

**5개로 나눠 실행하려면** 병렬 예제의 `job_count`에 5를 입력합니다. 각 작업이 `matrix.shard` 값(0~4)에 맞는 테스트를 맡도록 구성하세요. 같은 테스트를 그대로 넣으면 5번 반복됩니다. 배포는 한 번만 실행되도록 병렬 작업 밖에 두세요. Mac의 Linux ARM64와 GitHub의 Linux x64 양쪽에서 도구가 동작하는지도 확인하세요.

> **첫 실행**의 `minirunner.yml`은 단독으로 동작합니다. **기존 CI**에서 자동 배정을 재사용할 때만 별도 `choose-runner.yml`이 필요합니다.

![기존 CI에서 배정 파일을 저장하고 단일 또는 병렬 작업 예제를 복사하는 화면](screenshots/router-existing-ko.png)

## 문제 해결

| 보이는 증상 | 먼저 확인할 것 |
| --- | --- |
| 고정 모드에서 저장소 확인이 안 됨 | `gh auth status`로 github.com 계정과 저장소 관리자 권한을 확인하세요. 보관된 저장소나 공개·내부 저장소는 지원하지 않습니다. |
| 고정 러너가 일부만 등록됨 | Docker와 저장소의 Actions 정책을 확인하고 다시 시도하세요. 같은 이름과 등록 정보를 확인해 완료된 러너를 재사용합니다. |
| Docker 재연결 중 | MiniRunner가 다시 확인하므로 먼저 기다리세요. OrbStack이 꺼져 있다면 **OrbStack 열기**를 누르세요. [환경별 확인 방법](operations.ko.md#맥미니에서-docker-연결-확인) |
| Colima는 실행 중인데 Docker 연결 실패 | `docker --context colima info`를 확인하고 [재시작 및 Docker 검사](operations.ko.md#맥미니에서-docker-연결-확인)를 따르세요. |
| 일부 고정 러너만 오프라인 | 저장소별 등록에서는 전체 등록 중 이 Mac의 한도만큼만 켭니다. **저장소**에서 현재 배정을 확인하세요. |
| 고정 러너가 오프라인 | Mac과 Docker가 켜졌는지, 앱이 일시정지 상태인지, GitHub CLI 로그인이 유효한지 확인하세요. 볼륨을 잃어버렸다면 [복구 안내](operations.ko.md#고정-러너-관리)를 따르세요. |
| GitHub에 앱을 설치했는데 아무것도 실행되지 않음 | 선택한 저장소에 테스트 파일을 커밋했는지, Actions가 활성화됐는지 확인하세요. 앱 설치만으로 기존 CI의 라벨은 바뀌지 않습니다. |
| [Settings → Actions → Runners](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/monitor-and-troubleshoot)에 비어 있는 목록이 보임 | 자동 분산에서 일감이 없을 때는 정상입니다. 짧은 작업은 금방 목록에서 사라지므로 **Actions → MiniRunner check** 로그로 확인하세요. |
| 작업이 계속 Queued 상태 | Mac이 깨어 있는지, 실행 환경이 작동하는지, **개요**가 일시정지 상태인지, 여유 슬롯이 있는지 보세요. 작업의 `runs-on`과 앱의 라벨도 대조하세요. |
| 무료 러너 풀이 계속 자체 호스팅을 선택 | Mac에 빈자리가 있으면 정상입니다. 가득 찼으면 **러너 우선순위**의 한도 상태, 조직 권한, Blacksmith CLI 로그인, 마지막 갱신 시간을 확인하세요. |
| 자동 배정에서 `route`가 실패 | 저장소 변수, Variables 권한 승인, 배정 파일의 라벨을 확인하세요. 첫 게시 성공 후 **새 실행**을 시작하세요. |
| 앱 권한 확인 또는 저장 실패 | 같은 소유자의 활성 비공개 저장소만 선택했는지 확인하세요. 설치 승인 후 **다시 확인**을 누르세요. 확인 후 5분이 지나면 이전 단계에서 접근 권한을 다시 검사하세요. |
| Mac에서도 실행될 줄 알았는데 GitHub에서만 실행됨 | 기존 작업이 여전히 `ubuntu-latest`로 고정됐는지 확인하세요. 자동 배정이면 `route` 로그와 개요의 게시 시간을 확인하세요. |

**자동 분산에서 저장소를 더 연결하려면** 일시정지하고 작업이 끝나길 기다리세요. **저장소 → 운영 방식 및 저장소 변경**에서 실행 환경을 확인한 뒤 **GitHub에서 저장소 관리**로 이동하세요. [설치된 앱의 저장소 선택](https://docs.github.com/en/apps/using-github-apps/reviewing-and-modifying-installed-github-apps)을 바꾸고 **선택한 저장소 확인**으로 돌아와 저장합니다. 다시 시작한 뒤 새 저장소에도 워크플로를 추가하세요.

**자동 배정을 끄려면** 먼저 자동 배정 테스트와 기존 CI를 Mac 전용으로 되돌리고, 남은 `route` 의존성을 제거하세요. 기존 실행이 끝나면 앱에서 **이 Mac만**으로 전환합니다. [권한 정리와 전환 순서](operations.ko.md#github-자동-배정)를 참고하세요. Mac의 상태 게시만 끊으면 자동 배정이 계속 GitHub를 사용할 수 있습니다.

**창을 닫아도** 백그라운드에서 대기열을 확인합니다. Mac에서 새 작업을 잠깐 막으려면 **일시정지**, 실행 중인 작업을 마치고 감독 프로세스까지 종료하려면 [터미널에서](../README.ko.md#터미널에서-시작하기) `minirunner stop`을 사용하세요. `minirunner status`로 상태를 확인할 수 있습니다.

[처음으로](#minirunner-처음-쓰기) · [운영 가이드](operations.ko.md) · [팀용 권한 검토표](organization-approval.md)
