# Mac이 꺼졌을 때 새 CI 작업 전환하기

[MiniRunner 간편 연결](../../docs/quick-connect.ko.md)에서 **조직 → 무료 러너 풀**로 연결한 뒤 관리자가 한 번 설정합니다. 이 Worker는 선택 사항입니다. Mac이 켜져 있을 때만 배정한다면 설치 과정을 여기서 마쳐도 됩니다.

Worker는 [1분 주기 Cron Trigger](https://developers.cloudflare.com/workers/configuration/cron-triggers/)로 GitHub의 저장소 변수 두 개를 확인합니다. 외부 HTTP 진입점, 사용자 웹훅, 별도 배정 작업이 없습니다. 이미 배정된 작업은 옮길 수 없습니다.

| GitHub 저장소 변수 | 쓰는 곳 | 의미 |
| --- | --- | --- |
| `MINIRUNNER_MAC` | Mac 감독 프로세스 | 앱·설치·저장소, 신호 시각, 허용된 서비스, `online` / `offline` / `paused` |
| `MINIRUNNER` | 평상시 Mac, 종료·신호 만료 시 Worker | 다음 `runs-on` 라벨 하나. `self-hosted`, `ubuntu-latest`, `blacksmith-2vcpu-ubuntu-2404` 중 하나 |

## 1. 배포 전 확인

- **전용 GitHub App**을 신뢰하는 조직의 비공개 저장소에 **Only select repositories**로 설치합니다. 같은 저장소를 관리하는 Mac과 Worker는 각각 한 대와 한 개만 두세요. 개인 저장소, GitHub Auto, Hybrid용 설정에는 적용되지 않습니다.
- GitHub 조직의 **Actions 전체 예산**을 $0로 설정하고 한도 도달 시 사용을 중지합니다. Blacksmith 사용 시 **GitHub Actions → $0 → Block new work**를 확인합니다. 알림만 설정했거나 확인할 수 없으면 해당 서비스는 건너뜁니다. [GitHub 예산](https://docs.github.com/en/billing/how-tos/set-up-budgets) · [Blacksmith 지출 한도](https://docs.blacksmith.sh/blacksmith-administration/spend-limits)
- GitHub App의 **Settings → Private keys**에서 [서버 전용 개인 키](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/managing-private-keys-for-github-apps)를 발급합니다. 이 키로 앱 설치 권한을 사용할 수 있습니다. 관리자만 접근할 수 있도록 관리하세요. Mac용 설치 파일, 프로젝트 폴더, 일반 환경 설정, 채팅에 넣지 마세요.
- 저장소 하나당 CI에서 `runs-on: ${{ vars.MINIRUNNER || 'self-hosted' }}`를 사용합니다. 같은 이름의 조직 변수가 있으면 저장소 변수가 없는 동안 적용될 수 있으니 먼저 확인하세요.

## 2. 설정 파일 만들기

저장소 루트에서 시작하세요. Node.js 22.19 이상과 npm이 필요합니다. 앱을 다른 경로에 설치했다면 실행 파일 경로를 맞춥니다.

```sh
cd cloudflare/standby
MR=/Applications/MiniRunner.app/Contents/MacOS/minirunner
"$MR" standby config > wrangler.local.json
npm ci
npm test
npm run check
```

`wrangler.local.json`에 출력된 Worker 이름, 조직명, 설치 번호와 저장소 목록을 확인하세요. 이 파일은 로컬 전용이며 인증 정보가 없습니다. `npm run check`는 배포용 번들을 만들고 **실제 배포 없이** 로컬 workerd와 모의 GitHub로 실행합니다.

한 Worker는 [Free 플랜의 요청 수 제한](https://developers.cloudflare.com/workers/platform/limits/)을 고려해 최대 3개 저장소를 받습니다. 더 많다면 [설정 예시](wrangler.jsonc)를 복사해 각 Worker의 이름과 `MR_REPOSITORIES` 목록을 구분하세요. 소유자를 제외한 저장소 이름만 쉼표로 구분합니다. 범위를 나누면 다른 Worker의 대기열은 보이지 않습니다.

## 3. 조직 관리자가 배포

아래 명령은 **실제 Cloudflare 계정에 배포**합니다. 새 Worker 이름과 대상 계정을 확인한 다음 진행하세요. 첫 배포는 인증 정보가 없어 대기합니다. `secret put`은 [새 버전을 즉시 배포](https://developers.cloudflare.com/workers/configuration/secrets/)합니다. GitHub에서 받은 PEM 경로는 실제 파일로 바꾸세요.

```sh
npx wrangler login
npx wrangler deploy --config wrangler.local.json
openssl pkcs8 -topk8 -nocrypt -in "$HOME/secure/minirunner.pem" |
  npx wrangler secret put MR_APP_PRIVATE_KEY --config wrangler.local.json
```

Worker는 Octokit으로 앱 신원을 증명하고 설치 주체와 선택 범위를 확인한 뒤, 해당 저장소에 한해 **Actions 읽기, Variables 쓰기, 조직 Administration 읽기**로 제한한 단기 토큰을 요청합니다. 앱 개인 키 자체는 더 넓은 권한을 갖습니다. 키의 보관 위치와 Worker 관리자를 제한하세요.

### Blacksmith까지 쓰는 경우

기본 Worker는 GitHub만 확인합니다. Blacksmith 쪽은 **실험 기능**입니다. [공식 MCP 서비스](https://docs.blacksmith.sh/blacksmith-mcp/overview)에 사용할 별도 조직용 CLI 토큰을 아래 명령의 입력 프롬프트에서 등록합니다. Mac에 저장한 인증 정보를 가져오지 않습니다.

```sh
npx wrangler secret put BLACKSMITH_API_TOKEN --config wrangler.local.json
```

`https://mcp.blacksmith.sh/mcp`의 한도 조회 도구에서 조직, 러너 $0 강제 차단, 사용액 0, 차단되지 않은 상태를 구조화된 데이터로 확인해야 합니다. 서버가 다른 이름이나 형식으로 응답하면 Blacksmith를 제외합니다. 실제 조직에서 사용하는 응답 형식, 무료 사용량과 초과 차단이 확인되기 전에는 이 경로에 의존하지 마세요. Mac이 켜져 있을 때는 기존 [Blacksmith CLI](https://docs.blacksmith.sh/blacksmith-cli/overview)로 검사합니다.

## 4. 신호를 켜고 확인

1. **러너 우선순위 → 오프라인 전환 → 신호 켜기**를 누르거나 `"$MR" standby on`을 실행합니다. 감독 프로세스가 켜져 있는지 `"$MR" status`로 확인합니다.
2. 각 저장소의 **Settings → Secrets and variables → Actions → Variables**에서 `MINIRUNNER_MAC`의 `state`가 `online`이고 약 30초마다 갱신되는지 확인합니다. 값은 공급자 인증 정보가 없는 JSON입니다.
3. 실행 중인 작업이 없는 테스트 저장소에서 감독 프로세스를 정상 종료하면 `offline`을 게시합니다. 메뉴바 창만 닫으면 감독 프로세스가 계속 실행됩니다. 갑작스러운 전원 차단은 GitHub가 기록한 마지막 갱신 시각에서 **90초 초과** 시점부터 검사 대상입니다. 지연이 없으면 보통 마지막 신호로부터 90~150초 안에 확인합니다.
4. **새 테스트 실행**에서 라벨을 확인합니다. 사용 중인 서비스, 확인할 수 없는 예산이나 대기열은 제외합니다. 정상이면 GitHub, Blacksmith 순으로 시도하고, 둘 다 제외되면 `self-hosted`입니다. `npx wrangler tail --config wrangler.local.json`에서 `offline`, `updated`, `unchanged`, `skipped`, `errors` 집계를 확인할 수 있습니다.
5. Mac에서 MiniRunner를 다시 시작합니다. 새 신호가 도착하면 Mac이 배정을 재개합니다. Worker는 쓰기 직전에 저장소 공개 여부, 기존 라벨과 신호를 다시 확인합니다.

GitHub의 [변수 갱신 API](https://docs.github.com/en/rest/actions/variables#update-a-repository-variable)는 이 두 값을 한 번에 바꿀 수 없습니다. 동시 작업은 같은 라벨을 읽을 수 있습니다. 연결 오류, API 호출 제한, Worker 중단 시 마지막 라벨이 남을 수 있습니다. 이 방식은 비용이나 전환 시간을 보장하지 않습니다.

## 중지와 복구

- 일시정지하면 Mac이 `paused`와 `self-hosted`를 게시합니다. GitHub에서 두 값이 반영됐는지 확인하세요. `paused` 신호는 시간이 지나도 오프라인으로 취급하지 않습니다.
- 완전히 끄려면 **먼저** Worker의 Cron Trigger를 비활성화합니다. `"$MR" standby off`를 실행하고 GitHub에서 신호와 라벨을 확인한 뒤 필요 없는 변수와 비밀값을 정리합니다. 더 이상 사용하지 않는 개인 키는 GitHub에서 폐기하세요.
- Mac과 Worker가 모두 멈췄거나 권한이 끊겼다면 Worker를 비활성화하고 저장소 변수 `MINIRUNNER`를 직접 `self-hosted`로 되돌립니다. 자동 전환이 필요 없다면 워크플로를 고정 라벨로 변경하세요.
