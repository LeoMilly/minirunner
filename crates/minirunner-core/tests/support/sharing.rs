//! Simulate GitHub only. The ignored test uses the same fixtures but runs
//! registration, read-only identity mounts, hooks and handoff in real Docker.
use super::*;
use crate::fixed::{bindings, configuration};

const CLI: &str = r#"
test "$1" = api
test "$3" = github.com
printf '%s %s\n' "$5" "$6" >> api.log
case "$5 $6" in
  'GET repos/Acme/Web') cat web ;;
  'GET repos/Acme/Api') cat api ;;
  'GET orgs/Acme') echo '{"login":"Acme","id":71}' ;;
  'GET orgs/Acme/actions/runner-groups?per_page=100&page=1') cat groups ;;
  'GET orgs/Acme/actions/runner-groups/13/repositories?per_page=100&page=1')
    printf '{"total_count":2,"repositories":[%s]}' "$(cat web)" ;;
  'GET orgs/Acme/actions/runner-groups/13/repositories?per_page=100&page=2')
    if test -f incomplete; then echo '{"total_count":2,"repositories":[]}'
    else printf '{"total_count":2,"repositories":[%s]}' "$(cat api)"; fi ;;
  'GET repos/Acme/Web/actions/runners?name='*|'GET repos/Acme/Api/actions/runners?name='*|'GET orgs/Acme/actions/runners?name='*)
    name=${6##*=}
    if test -e "$name.entry"; then
        printf '{"total_count":1,"runners":[%s]}' "$(cat "$name.entry")"
    else echo '{"total_count":0,"runners":[]}'; fi ;;
  'GET orgs/Acme/actions/runner-groups/13/runners?per_page=100&page=1'|'GET repos/Acme/Web/actions/runners?per_page=100&page=1'|'GET repos/Acme/Api/actions/runners?per_page=100&page=1')
    entries=""
    count=0
    for file in *.entry; do
      test -e "$file" || continue
      [[ "$6" = "$(cat "$file.path")"* ]] || continue
      if test -f missing; then continue; fi
      entries="$entries$(cat "$file"),"
      count=$((count+1))
    done
    printf '{"total_count":%s,"runners":[%s]}' "$count" "${entries%,}" ;;
  'POST orgs/Acme/actions/runners/registration-token'|'POST repos/Acme/Web/actions/runners/registration-token'|'POST repos/Acme/Api/actions/runners/registration-token')
    echo '{"token":"token-from-fixture"}' ;;
  'GET repos/Acme/Api/actions/runs?status=queued&per_page=100'|'GET repos/Acme/Api/actions/runs?status=in_progress&per_page=100')
    echo '{"total_count":1,"workflow_runs":[{"id":12}]}' ;;
  'GET repos/Acme/Api/actions/runs/12/jobs?per_page=100&page=1')
    echo '{"total_count":6,"jobs":[{"id":11,"status":"queued","labels":["self-hosted"]},{"id":12,"status":"queued","labels":["Self-Hosted","linux","ARM64"]},{"id":13,"status":"queued","labels":["self-hosted","macOS"]},{"id":14,"status":"queued","labels":["ubuntu-latest"]},{"id":15,"status":"queued","labels":["blacksmith-4vcpu-ubuntu-2404"]},{"id":16,"status":"in_progress","labels":["self-hosted"]}]}' ;;
  *) exit 91 ;;
esac
"#;

const REGISTER: &str = r#"
test "$1 $2" = '--context colima' || test "$1 $2" = '--context orbstack' || test "$1 $2" = '--context desktop-linux'
if [[ "$3" = run && "$*" != *"--network none"* ]]; then
  url="${@: -3:1}"
  name="${@: -2:1}"
  group="${!#}"
  case "$url $group" in
    'https://github.com/Acme Mac pool') path=orgs/Acme/actions/runner-groups/13/runners ;;
    'https://github.com/Acme/Web '|'https://github.com/Acme/Api ') path=repos/${url#https://github.com/}/actions/runners ;;
    *) exit 91 ;;
  esac
  id=$(($(grep -c '^POST ' api.log)+100))
  if test -e real-docker; then
    docker "$1" "$2" run --network=none \
        -e "FIXTURE_ID=$id" -v "$PWD/config.sh:/home/runner/config.sh:ro" "${@:4}"
  else
    IFS= read -r token
    test "$token" = token-from-fixture
    printf '{"agentId":%s,"agentName":"%s","gitHubUrl":"%s"}' "$id" "$name" "$url" > "$name.settings"
    cat "$name.settings"
  fi
  echo "$path" > "$name.entry.path"
  printf '{"id":%d,"name":"%s","status":"offline","busy":false}' "$id" "$name" > "$name.entry"
  exit 0
fi
if test -e real-docker; then exec docker "$@"; fi
if test "$3" = volume; then
    if test "$4" = create; then echo "${6#*=}" > "$7.label"; else cat "${!#}.label"; fi
    exit 0
fi
for arg in "$@"; do
    if [[ "$arg" = type=volume,* ]]; then
        data=${arg#*source=minirunner-}
        cat "${data%%-identity,*}.settings"
        exit 0
    fi
done
exit 92
"#;

const POLICIES: &str = r#"{"total_count":1,"runner_groups":[{"id":13,"name":"Mac pool","inherited":false,"visibility":"selected","allows_public_repositories":false}]}"#;
fn fixtures(root: &Path) -> Tools {
    fs::write(root.join("web"), REPO).unwrap();
    fs::write(
        root.join("api"),
        REPO.replace("Web", "Api").replace("42", "43"),
    )
    .unwrap();
    fs::write(root.join("groups"), POLICIES).unwrap();
    Tools {
        gh: script(root, "gh", CLI),
        docker: script(root, "register-docker", REGISTER),
    }
}
fn selection(org: bool) -> Selection {
    if org {
        Selection::parse("Acme", Some("Mac pool")).unwrap()
    } else {
        Selection::parse("Acme/Web,Acme/Api", None).unwrap()
    }
}

#[tokio::test]
async fn sharing_commits_only_reviewed_identities_and_reuses_them_across_reordering() {
    for org in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let tools = fixtures(root);
        let review = tools.review(&selection(org)).await.unwrap();
        let runtime = LinuxRuntime::Colima;
        let mut config = Config::default();
        let mut initial = None;
        for count in [2, 1, 2] {
            let mut request = review.clone();
            if !org && count == 1 {
                request.repositories.reverse();
            }
            let result = tools
                .register(root, &config, &request, runtime, count)
                .await
                .unwrap();
            if initial.is_none() {
                initial = Some(result.clone());
            }
            if count == 2 {
                assert_eq!(Some(&result), initial.as_ref());
            }
            config = configuration(&config, request.target(), result, runtime, 2).unwrap();
            assert!(review.matches(&config.github));
            assert_eq!(bindings(&config.github).len(), if org { 1 } else { 2 });
            tools.verify_access(&config).await.unwrap();
        }
        let api = fs::read_to_string(root.join("api.log")).unwrap();
        assert_eq!(
            api.lines().filter(|s| s.starts_with("POST ")).count(),
            if org { 2 } else { 4 }
        );
        assert!(!config.to_toml().unwrap().contains("token-from-fixture"));
        fs::write(root.join("missing"), []).unwrap();
        assert!(tools.verify_access(&config).await.is_err());
        fs::remove_file(root.join("missing")).unwrap();
        fs::write(
            root.join("api"),
            REPO.replace("Web", "Api").replace("42", "44"),
        )
        .unwrap();
        assert!(tools.verify_access(&config).await.is_err());
        assert!(tools
            .register(root, &config, &review, runtime, 3)
            .await
            .is_err());
    }
}

#[tokio::test]
async fn organization_requires_an_exact_active_private_allowlist_before_writing_anything() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tools = fixtures(root);
    let approved = tools.review(&selection(true)).await.unwrap();
    assert_eq!(approved.names(), "Acme/Api, Acme/Web");
    for policy in [
        POLICIES.replace("selected", "all"),
        POLICIES.replace("selected", "private"),
        POLICIES.replace("inherited\":false", "inherited\":true"),
        POLICIES.replace("repositories\":false", "repositories\":true"),
        POLICIES.replace("13", "18"),
    ] {
        fs::write(root.join("groups"), policy).unwrap();
        assert!(tools
            .register(root, &Config::default(), &approved, LinuxRuntime::Colima, 2)
            .await
            .is_err());
    }
    fs::write(root.join("groups"), POLICIES).unwrap();
    fs::write(root.join("incomplete"), []).unwrap();
    assert!(tools.review(&selection(true)).await.is_err());
    fs::remove_file(root.join("incomplete")).unwrap();
    for repo in [
        REPO.replace("private\":true", "private\":false"),
        REPO.replace("archived\":false", "archived\":true"),
        REPO.replace("Acme/Web", "Other/Web"),
        REPO.replace("42", "43"),
    ] {
        fs::write(root.join("web"), repo).unwrap();
        assert!(tools.review(&selection(true)).await.is_err());
    }
    assert!(!fs::read_to_string(root.join("api.log"))
        .unwrap()
        .contains("POST "));
}

#[tokio::test]
async fn cli_queue_reads_deduplicate_runs_and_match_the_actual_container_platform() {
    let temp = tempfile::tempdir().unwrap();
    let tools = fixtures(temp.path());
    for (platform, expected) in [("linux/arm64", 2), ("linux/amd64", 1)] {
        let (sample, calls) = tools.sample_for_test("Acme/Api", platform).await;
        assert_eq!(sample.unwrap().local, expected);
        assert_eq!(calls, 3);
    }
}

use crate::engine::lifecycle::Fleet;
use crate::monitor::Sample;
use crate::runner::{CommandSpawner, OnDemandJit, Worker};
use crate::timeutil::now_unix;

struct Sandbox(LinuxRuntime, Vec<Identity>);
impl Sandbox {
    fn docker(&self, args: &[&str]) -> std::process::Output {
        docker_command(&resolve_tool("docker"))
            .args(docker_args(self.0, args))
            .output()
            .unwrap()
    }
    fn hook(&self, w: &Worker, name: &str, id: u64, accepted: bool) {
        let result = self.docker(&[
            "exec",
            "-e",
            &format!("GITHUB_REPOSITORY={name}"),
            "-e",
            &format!("GITHUB_REPOSITORY_ID={id}"),
            "-e",
            "GITHUB_JOB=build",
            &w.handle,
            "bash",
            "-c",
            r#"exec "$ACTIONS_RUNNER_HOOK_JOB_STARTED""#,
        ]);
        assert_eq!(
            result.status.success(),
            accepted,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    fn finish(&self, w: &Worker) {
        let result = self.docker(&[
            "exec",
            &w.handle,
            "bash",
            "-c",
            r#"exec "$ACTIONS_RUNNER_HOOK_JOB_COMPLETED""#,
        ]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        for slot in &self.1 {
            self.docker(&["rm", "-f", &format!("minirunner-{}", slot.name())]);
            self.docker(&["volume", "rm", &slot.volume()]);
        }
    }
}

#[tokio::test]
#[ignore = "requires Colima, OrbStack or Docker Desktop and the official runner image"]
async fn docker_shared_group_and_personal_handoff_with_one_slot() {
    for org in [false, true] {
        let (runtime, temp) = crate::runner::smoke::environment();
        let root = temp.path().canonicalize().unwrap();
        let tools = fixtures(&root);
        fs::write(root.join("real-docker"), []).unwrap();
        script(
            &root,
            "config.sh",
            r#"
test "$ACTIONS_RUNNER_INPUT_TOKEN" = token-from-fixture
test "$1" = --unattended
test "$4" = --name
if test "$3" = https://github.com/Acme; then
    test "$#" = 9
    test "$8" = --runnergroup
    test "$9" = "Mac pool"
else
    test "$#" = 7
fi
echo test-credential > .credentials
echo test-key > .credentials_rsaparams
printf '{"agentId":%s,"agentName":"%s","gitHubUrl":"%s"}' "$FIXTURE_ID" "$5" "$3" > .runner
"#,
        );
        script(
            &root,
            "run.sh",
            r#"
test "$(id -un)" = runner
test ! -w /identity/.credentials
test -z "${ACTIONS_RUNNER_INPUT_TOKEN:-}"
cmp .runner /identity/.runner
touch _work/ready
trap 'exit 0' TERM INT
while :; do sleep 0.1; done
"#,
        );
        let docker = script(
            &root,
            "docker-listener",
            r#"
if test "$3" = run; then
    exec docker "$1" "$2" run --network=none -v "$PWD/run.sh:/home/runner/run.sh:ro" "${@:4}"
fi
exec docker "$@"
"#,
        );
        let review = tools.review(&selection(org)).await.unwrap();
        let base = Config::default();
        let saved = tools
            .register(&root, &base, &review, runtime, 1)
            .await
            .unwrap();
        let mut cfg = configuration(&base, review.target(), saved, runtime, 1).unwrap();
        cfg.cache.root_dir = root.join("cache").display().to_string();
        let sandbox = Sandbox(
            runtime,
            bindings(&cfg.github)
                .into_iter()
                .flat_map(|b| b.slots.to_vec())
                .collect(),
        );
        assert_eq!(sandbox.1.len(), if org { 1 } else { 2 });
        tools.verify_access(&cfg).await.unwrap();
        let open = || {
            let mut e = Fleet::new(
                cfg.clone(),
                CommandSpawner {
                    docker_bin: docker.clone(),
                },
                OnDemandJit,
                root.join("work"),
            )
            .unwrap();
            let lock = e.acquire().unwrap();
            (e, lock)
        };
        let (mut e, lock) = open();
        let start = now_unix();
        let step = |e: &mut Fleet, t| {
            e.fixed_cycle(Sample::healthy(start + t), Ok(())).unwrap();
            assert_eq!(e.snapshot().last_error, None);
            assert_eq!(e.workers().len(), 1);
        };
        step(&mut e, 0);
        let first = e.workers()[0].clone();
        wait_for_ready(&first).await;
        sandbox.hook(&first, "Acme/Unknown", 76, false);
        sandbox.hook(&first, "Acme/Web", 1000, false);
        if org {
            sandbox.hook(&first, "Acme/Web", 42, true);
            step(&mut e, 1);
            assert_eq!(e.snapshot().active_slots, 1);
            sandbox.finish(&first);
            step(&mut e, 2);
            sandbox.hook(&first, "Acme/Api", 43, true);
            step(&mut e, 3);
            assert_eq!(e.snapshot().distribution.local, 2);
            assert_eq!(e.snapshot().workers[0].repository, "Acme/Api");
            assert_eq!(e.workers()[0].handle, first.handle);
        } else {
            assert_eq!(first.registration.as_ref().unwrap().target, "Acme/Web");
            sandbox.hook(&first, "Acme/Api", 43, false);
            let (sample, _) = tools.sample_for_test("Acme/Api", "linux/arm64").await;
            e.observe_fixed_queue("Acme/Api".into(), sample, start + 15);
            step(&mut e, 15);
            let second = &e.workers()[0];
            wait_for_ready(second).await;
            assert_ne!(second.handle, first.handle);
            assert_eq!(second.registration.as_ref().unwrap().target, "Acme/Api");
            assert!(!sandbox.docker(&["inspect", &first.handle]).status.success());
            sandbox.hook(second, "Acme/Web", 42, false);
            sandbox.hook(second, "Acme/Api", 43, true);
            step(&mut e, 16);
        }
        let current = e.workers()[0].clone();
        drop(e);
        drop(lock);
        fs::remove_file(root.join("work/fleet.json")).unwrap();
        let (mut restored, _lock) = open();
        assert_eq!(restored.workers().len(), 1);
        assert_eq!(restored.workers()[0].handle, current.handle);
        step(&mut restored, 17);
        assert_eq!(restored.snapshot().active_slots, 1);
        fs::write(root.join("missing"), []).unwrap();
        let access = tools.verify_access(&cfg).await;
        assert!(access.is_err());
        restored
            .fixed_cycle(Sample::healthy(start + 18), access)
            .unwrap();
        assert_eq!(
            restored.workers()[0].state,
            crate::runner::WorkerState::Draining
        );
        sandbox.finish(&current);
        sandbox.hook(&current, "Acme/Api", 43, false);
    }
}

async fn wait_for_ready(w: &Worker) {
    for _ in 0..100 {
        if w.work_dir.join("ready").exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("listener did not mount its fixed identity");
}
