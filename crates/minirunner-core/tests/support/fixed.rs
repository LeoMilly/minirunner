//! Exercise the real registration script, hooks, recovery and Docker storage.
//! No GitHub traffic. The only stand-ins in the runner image are config.sh and
//! run.sh, supplied through read-only mounts in network-isolated containers.
use super::*;
use crate::engine::lifecycle::Fleet;
use crate::monitor::Sample;
use crate::runner::{CommandSpawner, OnDemandJit, WorkerState};
use crate::timeutil::now_unix;

struct Sandbox(LinuxRuntime, Registrations);
impl Sandbox {
    fn docker(&self, args: &[&str]) -> std::process::Output {
        docker_command(&resolve_tool("docker"))
            .args(docker_args(self.0, args))
            .output()
            .unwrap()
    }
    fn hook(&self, id: &str, script: &str) {
        let result = self.docker(&["exec", "-e", "GITHUB_JOB=smoke", id, "bash", "-c", script]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        for slot in &self.1.slots {
            self.docker(&["rm", "-f", &format!("minirunner-{}", slot.name())]);
            self.docker(&["volume", "rm", &slot.volume()]);
        }
    }
}

#[tokio::test]
#[ignore = "requires Colima, OrbStack or Docker Desktop and the official runner image"]
async fn docker_fixed_runners_reuse_identities_after_restart_and_resize() {
    let (runtime, temp) = crate::runner::smoke::environment();
    let root = temp.path().canonicalize().unwrap();
    let registrations = Registrations {
        sharing: None,
        repository_id: 42,
        slots: (1..=3)
            .map(|runner_id| {
                let mut key = crate::manifest::generate_state().unwrap();
                key.replace_range(..1, &runner_id.to_string());
                Identity { key, runner_id }
            })
            .collect(),
    };
    let sandbox = Sandbox(runtime, registrations.clone());
    script(
        &root,
        "config.sh",
        r#"
test "$ACTIONS_RUNNER_INPUT_TOKEN" = fixture-token
test "$1" = --unattended
test "$2" = --url
test "$4" = --name
test "$7" = _work
test "$#" = 7
echo test-credential > .credentials
echo test-key > .credentials_rsaparams
id=${5:9:1}
printf '{"agentId":%s,"agentName":"%s","gitHubUrl":"%s"}' "$id" "$5" "$3" > .runner
"#,
    );
    script(
        &root,
        "run.sh",
        r#"
test "$(id -un)" = runner
test -z "${ACTIONS_RUNNER_INPUT_TOKEN:-}"
test "$#" = 0
cmp .credentials /identity/.credentials
cmp .credentials_rsaparams /identity/.credentials_rsaparams
cmp .runner /identity/.runner
test ! -w /identity/.credentials
touch _work/ready
trap 'exit 0' TERM INT
while :; do sleep 0.1; done
"#,
    );
    let tools = Tools {
        gh: script(
            &root,
            "fake-gh",
            r#"test "$5" = POST; echo '{"token":"fixture-token"}'"#,
        ),
        docker: script(
            &root,
            "isolated-docker",
            r#"
if [[ "$3" = run && "$*" != *"--network none"* ]]; then
    exec docker "$1" "$2" run --network=none \
        -v "$PWD/config.sh:/home/runner/config.sh:ro" \
        -v "$PWD/run.sh:/home/runner/run.sh:ro" "${@:4}"
fi
exec docker "$@"
"#,
        ),
    };
    let repo = check_metadata("Acme/Web", REPO.as_bytes()).unwrap();
    let mut config = crate::fixed::configuration(
        &Config::default(),
        &repo.name,
        registrations.clone(),
        runtime,
        1,
    )
    .unwrap();
    config.cache.root_dir = root.join("cache").display().to_string();
    for slot in &registrations.slots {
        for existing in [None, Some(slot.runner_id)] {
            let id = tools
                .identity(
                    (&repo).into(),
                    slot,
                    runtime,
                    &config.runners.container_platform,
                    existing,
                )
                .await
                .unwrap();
            assert_eq!(id, slot.runner_id);
        }
    }

    let open = || {
        let mut fleet = Fleet::new(
            config.clone(),
            CommandSpawner {
                docker_bin: tools.docker.clone(),
            },
            OnDemandJit,
            root.join("work"),
        )
        .unwrap();
        let owner = fleet.acquire().unwrap();
        (fleet, owner)
    };
    let step = |fleet: &mut Fleet| {
        fleet
            .fixed_cycle(Sample::healthy(now_unix()), Ok(()))
            .unwrap();
        assert_eq!(fleet.snapshot().last_error, None);
    };
    let (mut fleet, owner) = open();
    step(&mut fleet);
    assert_eq!(fleet.workers().len(), 3);
    for w in fleet.workers() {
        for _ in 0..80 {
            if w.work_dir.join("ready").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            w.work_dir.join("ready").exists(),
            "listener failed its identity checks"
        );
        let inspect = sandbox.docker(&["inspect", &w.handle]);
        assert!(inspect.status.success());
        assert!(!String::from_utf8_lossy(&inspect.stdout).contains("fixture-token"));
    }
    let handle = fleet.workers()[0].handle.clone();
    let begin = r#"export GITHUB_REPOSITORY=Acme/Web GITHUB_REPOSITORY_ID=42; exec "$ACTIONS_RUNNER_HOOK_JOB_STARTED""#;
    let end = r#"exec "$ACTIONS_RUNNER_HOOK_JOB_COMPLETED""#;
    sandbox.hook(&handle, begin);
    step(&mut fleet);
    assert_eq!(fleet.snapshot().active_slots, 1);
    // A missed Docker probe must not replace a busy listener or advertise
    // its idle neighbours. On recovery keep the same container handles.
    let before = fleet
        .workers()
        .iter()
        .map(|w| w.handle.clone())
        .collect::<Vec<_>>();
    fleet.set_docker_available(false);
    step(&mut fleet);
    assert_eq!(fleet.snapshot().free_slots, 0);
    assert_eq!(fleet.snapshot().active_slots, 1);
    fleet.set_docker_available(true);
    step(&mut fleet);
    assert_eq!(fleet.snapshot().free_slots, 2);
    assert_eq!(
        before,
        fleet
            .workers()
            .iter()
            .map(|w| w.handle.clone())
            .collect::<Vec<_>>()
    );
    sandbox.hook(&handle, end);
    step(&mut fleet);
    sandbox.hook(&handle, begin);
    step(&mut fleet);
    assert_eq!(fleet.snapshot().distribution.local, 2);
    assert_eq!(fleet.workers()[0].handle, handle);

    // Simulate the crash window between docker run and saving fleet.json.
    let ui = Fleet::new(
        config.clone(),
        CommandSpawner::default(),
        OnDemandJit,
        root.join("work"),
    )
    .unwrap();
    assert!(ui.check_transition(&Config::default()).is_err());
    drop(fleet);
    drop(owner);
    fs::remove_file(root.join("work/fleet.json")).unwrap();
    let (mut recovered, _owner) = open();
    assert_eq!(recovered.workers().len(), 3);
    assert_eq!(recovered.workers()[0].handle, handle);
    recovered.pause();
    step(&mut recovered);
    assert_eq!(recovered.workers().len(), 1);
    assert_eq!(recovered.workers()[0].state, WorkerState::Draining);
    sandbox.hook(&handle, end);
    let blocked = sandbox.docker(&["exec", &handle, "bash", "-c", begin]);
    assert!(!blocked.status.success());
    step(&mut recovered);
    assert_eq!(recovered.workers().len(), 1);
    tokio::time::sleep(Duration::from_secs(9)).await;
    step(&mut recovered);
    assert!(recovered.workers().is_empty());
    for slot in &registrations.slots {
        assert!(sandbox
            .docker(&["volume", "inspect", &slot.volume()])
            .status
            .success());
    }
    let mut smaller = registrations.clone();
    smaller.slots.truncate(1);
    let one = crate::fixed::configuration(&config, &repo.name, smaller, runtime, 1).unwrap();
    recovered.reload_controls(one).unwrap();
    recovered.resume();
    step(&mut recovered);
    assert_eq!(recovered.workers().len(), 1);
    assert_ne!(recovered.workers()[0].handle, handle);
    assert_eq!(
        recovered.workers()[0]
            .registration
            .as_ref()
            .unwrap()
            .runner_id,
        registrations.slots[0].runner_id
    );
    recovered.pause();
    step(&mut recovered);
    assert!(recovered.workers().is_empty());
    recovered.reload_controls(config.clone()).unwrap();
    recovered.resume();
    step(&mut recovered);
    assert_eq!(recovered.workers().len(), 3);
    for (w, slot) in recovered.workers().iter().zip(&registrations.slots) {
        assert_eq!(w.id, slot.name());
        assert_eq!(w.registration.as_ref().unwrap().runner_id, slot.runner_id);
    }
    recovered.pause();
    step(&mut recovered);
    assert!(recovered.workers().is_empty());
}
