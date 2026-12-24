use super::*;
use std::os::unix::fs::PermissionsExt;

fn script(root: &Path, name: &str, body: &str) -> String {
    let file = root.join(name);
    fs::write(
        &file,
        format!("#!/bin/bash\nset -eu\ncd \"$(dirname \"$0\")\"\n{body}"),
    )
    .unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    file.display().to_string()
}

const REPO: &str = r#"{"id":42,"full_name":"Acme/Web","default_branch":"main","private":true,"visibility":"private","archived":false,"disabled":false,"permissions":{"admin":true}}"#;

#[test]
fn require_a_canonical_private_active_admin_target() {
    assert_eq!(check_metadata("acme/web", REPO.as_bytes()).unwrap().id, 42);
    for (from, to) in [
        ("Acme/Web", "other/web"),
        ("42", "0"),
        ("\"private\":true", "\"private\":false"),
        ("\"visibility\":\"private\"", "\"visibility\":\"internal\""),
        ("\"admin\":true", "\"admin\":false"),
        ("\"disabled\":false", "\"disabled\":true"),
        ("\"archived\":false", "\"archived\":true"),
        ("\"permissions\"", "\"unused\""),
    ] {
        assert!(
            check_metadata("acme/web", REPO.replace(from, to).as_bytes()).is_err(),
            "{from}"
        );
    }
}

fn mock(root: &Path) -> Tools {
    fs::write(root.join("repo"), REPO).unwrap();
    Tools {
        gh: script(
            root,
            "gh",
            r#"
test "$1" = api
test "$3" = github.com
test "$GH_PROMPT_DISABLED" = 1
case "$5 $6" in
  'GET repos/Acme/Web') cat repo ;;
  'GET repos/Acme/Web/actions/runners?name=mr-fixed-'*)
    name=${6##*=}
    if [[ -e "$name.remote" ]]; then
      id=$(cat "$name.remote")
      status=offline
      if [[ -e online || -e "$name.online" ]]; then status=online; fi
      printf '{"total_count":1,"runners":[{"name":"%s","id":%d,"status":"%s","busy":false}]}' "$name" "$id" "$status"
    else
      echo '{"total_count":0,"runners":[]}'
    fi ;;
  'POST repos/Acme/Web/actions/runners/registration-token')
    echo request >> requests
    printf '{"token":"never-on-command-line"}' ;;
  *) exit 1 ;;
esac
"#,
        ),
        docker: script(
            root,
            "docker",
            r#"
context=colima
if [[ -f expected-context ]]; then context=$(cat expected-context); fi
test "$1 $2" = "--context $context"
shift 2
printf '%s\n' "$@" >> args
if [[ "$1" = volume ]]; then
    if [[ "$2" = inspect ]]; then
        if [[ -e mismatch ]]; then echo 43; else echo 42; fi
    else
        test "$2" = create
        test "$4" = 'com.minirunner.fixed-repository=42'
    fi
    exit 0
fi
test "$1" = run
for arg in "$@"; do
    if [[ "$arg" = type=volume,* ]]; then
        data=${arg#*source=minirunner-}
        name=${data%%-identity,*}
    fi
done
if [[ "$*" != *'--network none'* ]]; then
    IFS= read -r input
    test "$input" = never-on-command-line
    test "$name" = "${@: -2:1}"
    test ! -e "$name.remote"
    id=$(( $(wc -l < requests) ))
    if [[ "$id" -eq 2 && -e fail || -e "fail-$id" ]]; then
        echo "$input" >&2
        echo "$input"
        exit 1
    fi
    echo "$id" > "$name.remote"
else
    id=$(cat "$name.remote")
    test "$*" != *'--user 0'*
fi
printf '{"agentId":%d,"agentName":"%s","gitHubUrl":"https://github.com/Acme/Web"}' "$id" "$name"
"#,
        ),
    }
}

#[tokio::test]
async fn retry_reuses_first_registration_without_ever_serializing_a_token() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tools = mock(root);
    let repo = tools.inspect("Acme/Web").await.unwrap();
    let review = Review {
        repositories: vec![repo.clone()],
        group: None,
    };
    let base = Config::default();
    let register = || tools.register(root, &base, &review, LinuxRuntime::Colima, 2);
    let requests = || {
        fs::read_to_string(root.join("requests"))
            .unwrap()
            .lines()
            .count()
    };
    fs::write(root.join("fail"), []).unwrap();
    let err = register().await.unwrap_err();
    assert_eq!(err, REGISTRATION);
    let ids = root.join("fixed/42-colima.json");
    let partial: Vec<Identity> = serde_json::from_slice(&fs::read(&ids).unwrap()).unwrap();
    assert_eq!(partial[0].runner_id, 1);
    assert_eq!(partial[1].runner_id, 0);
    assert_eq!(requests(), 2);
    fs::remove_file(root.join("fail")).unwrap();
    let pair = register().await.unwrap();
    assert_eq!(pair.slots[0], partial[0]);
    assert_eq!(pair.slots[1].key, partial[1].key);
    assert_eq!(pair.slots[1].runner_id, 3);
    assert_eq!(register().await.unwrap(), pair);
    assert_eq!(requests(), 3);
    for path in [ids, root.join("args")] {
        let content = fs::read_to_string(path).unwrap();
        for secret in [
            "never-on-command-line",
            "--token",
            "--jitconfig",
            "--ephemeral",
            "--replace",
        ] {
            assert!(!content.contains(secret));
        }
    }
    fs::write(root.join("online"), []).unwrap();
    assert!(register().await.unwrap_err().contains("offline"));
    fs::remove_file(root.join("online")).unwrap();
    fs::write(root.join("mismatch"), []).unwrap();
    assert_eq!(register().await.unwrap_err(), STORAGE);
    fs::write(root.join("repo"), REPO.replace("42", "43")).unwrap();
    assert!(register().await.unwrap_err().contains("changed"));
    assert_eq!(requests(), 3);
}

#[tokio::test]
async fn switching_to_orbstack_keeps_the_previous_identities_for_a_return_to_colima() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tools = mock(root);
    let review = Review {
        repositories: vec![tools.inspect("Acme/Web").await.unwrap()],
        group: None,
    };
    let mut cfg = Config::default();
    let mut previous = None;
    for runtime in [
        LinuxRuntime::Colima,
        LinuxRuntime::OrbStack,
        LinuxRuntime::Colima,
    ] {
        fs::write(
            root.join("expected-context"),
            runtime.docker_context().unwrap(),
        )
        .unwrap();
        let ids = tools
            .register(root, &cfg, &review, runtime, 2)
            .await
            .unwrap();
        match (&previous, runtime) {
            (None, _) => previous = Some(ids.clone()),
            (Some(first), LinuxRuntime::OrbStack) => {
                for slot in &ids.slots {
                    assert!(first
                        .slots
                        .iter()
                        .all(|old| old.key != slot.key && old.runner_id != slot.runner_id));
                }
            }
            (Some(first), _) => assert_eq!(&ids, first),
        }
        cfg = crate::fixed::configuration(&cfg, "Acme/Web", ids, runtime, 2).unwrap();
    }
    assert!(root.join("fixed/42-colima.json").is_file());
    assert!(root.join("fixed/42-orbstack.json").is_file());
    assert_eq!(
        fs::read_to_string(root.join("requests"))
            .unwrap()
            .lines()
            .count(),
        4
    );
}

#[tokio::test]
async fn registration_lock_and_changed_privacy_block_all_writes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tools = mock(root);
    let repo = tools.inspect("Acme/Web").await.unwrap();
    let review = Review {
        repositories: vec![repo.clone()],
        group: None,
    };
    let base = Config::default();
    fs::create_dir(root.join("fixed")).unwrap();
    let lock = fs::File::create(root.join("fixed/.lock")).unwrap();
    lock.try_lock().unwrap();
    let register = || tools.register(root, &base, &review, LinuxRuntime::Colima, 2);
    assert!(register().await.unwrap_err().contains("in progress"));
    lock.unlock().unwrap();
    fs::write(
        root.join("repo"),
        REPO.replace("\"private\":true", "\"private\":false"),
    )
    .unwrap();
    assert!(register().await.unwrap_err().contains("private"));
    assert!(!root.join("args").exists() && !root.join("requests").exists());
}

#[tokio::test]
async fn resizing_reuses_the_journal_and_only_checks_active_identities() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tools = mock(root);
    let repo = tools.inspect("Acme/Web").await.unwrap();
    let review = Review {
        repositories: vec![repo.clone()],
        group: None,
    };
    let runtime = LinuxRuntime::Colima;
    let mut base = Config::default();
    let mut all = Vec::new();
    for count in [1, 2, 5, 1, 3, 8, 2] {
        let registrations = tools
            .register(root, &base, &review, runtime, count)
            .await
            .unwrap();
        for (old, new) in all.iter().zip(&registrations.slots) {
            assert_eq!(old, new);
        }
        if registrations.slots.len() > all.len() {
            all = registrations.slots.clone();
        }
        assert_eq!(registrations.slots.len(), count as usize);
        assert_eq!(
            fs::read_to_string(root.join("requests"))
                .unwrap()
                .lines()
                .count(),
            all.len()
        );
        base = crate::fixed::configuration(&base, &repo.name, registrations, runtime, 2).unwrap();
        tools.verify_access(&base).await.unwrap();
    }
    let journal = root.join("fixed/42-colima.json");
    assert_eq!(
        serde_json::from_slice::<Vec<Identity>>(&fs::read(journal).unwrap()).unwrap(),
        all
    );
    fs::remove_file(root.join(format!("{}.remote", all[7].name()))).unwrap();
    tools.verify_access(&base).await.unwrap();
    let restored = tools
        .register(root, &base, &review, runtime, 8)
        .await
        .unwrap();
    assert_eq!(restored.slots[..7], all[..7]);
    assert_eq!(restored.slots[7].key, all[7].key);
    assert_eq!(restored.slots[7].runner_id, 9);
    base = crate::fixed::configuration(&base, &repo.name, restored, runtime, 2).unwrap();
    fs::remove_file(root.join(format!("{}.remote", all[5].name()))).unwrap();
    assert!(tools
        .verify_access(&base)
        .await
        .unwrap_err()
        .contains("removed"));
}

#[tokio::test]
async fn invalid_sizes_and_online_removed_listeners_do_not_change_the_journal() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tools = mock(root);
    let repo = tools.inspect("Acme/Web").await.unwrap();
    let review = Review {
        repositories: vec![repo.clone()],
        group: None,
    };
    let runtime = LinuxRuntime::Colima;
    let base = Config::default();
    for count in [0, 9, u32::MAX] {
        assert!(tools
            .register(root, &base, &review, runtime, count)
            .await
            .is_err());
    }
    assert!(!root.join("fixed").exists() && !root.join("requests").exists());
    let active = tools
        .register(root, &base, &review, runtime, 3)
        .await
        .unwrap();
    let journal = root.join("fixed/42-colima.json");
    let original = fs::read(&journal).unwrap();
    let online = root.join(format!("{}.online", active.slots[2].name()));
    fs::write(&online, []).unwrap();
    let base = crate::fixed::configuration(&base, &repo.name, active, runtime, 2).unwrap();
    assert!(tools
        .register(root, &base, &review, runtime, 1)
        .await
        .unwrap_err()
        .contains("offline"));
    assert_eq!(fs::read(&journal).unwrap(), original);
    fs::write(&journal, "[]").unwrap();
    assert_eq!(
        tools
            .register(root, &base, &review, runtime, 1)
            .await
            .unwrap_err(),
        STORAGE
    );
    fs::remove_file(&journal).unwrap();
    fs::remove_file(online).unwrap();
    // If the journal is missing, first recover the saved registrations, including
    // those that will no longer be active. A future increase can still reuse them.
    let one = tools
        .register(root, &base, &review, runtime, 1)
        .await
        .unwrap();
    assert_eq!(one.slots.len(), 1);
    assert_eq!(fs::read(&journal).unwrap(), original);
    assert_eq!(
        fs::read_to_string(root.join("requests"))
            .unwrap()
            .lines()
            .count(),
        3
    );
}

#[tokio::test]
async fn failed_growth_can_resume_after_an_intermediate_shrink() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let tools = mock(root);
    let repo = tools.inspect("Acme/Web").await.unwrap();
    let review = Review {
        repositories: vec![repo.clone()],
        group: None,
    };
    let runtime = LinuxRuntime::Colima;
    let base = Config::default();
    let initial = tools
        .register(root, &base, &review, runtime, 2)
        .await
        .unwrap();
    let base = crate::fixed::configuration(&base, &repo.name, initial.clone(), runtime, 2).unwrap();
    fs::write(root.join("fail-4"), []).unwrap();
    assert_eq!(
        tools
            .register(root, &base, &review, runtime, 5)
            .await
            .unwrap_err(),
        REGISTRATION
    );
    tools.verify_access(&base).await.unwrap();
    let journal = root.join("fixed/42-colima.json");
    let partial: Vec<Identity> = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    assert_eq!(partial.len(), 4);
    assert_eq!(partial[3].runner_id, 0);
    let small = tools
        .register(root, &base, &review, runtime, 1)
        .await
        .unwrap();
    assert_eq!(small.slots, initial.slots[..1]);
    let base = crate::fixed::configuration(&base, &repo.name, small, runtime, 2).unwrap();
    let final_ids = tools
        .register(root, &base, &review, runtime, 5)
        .await
        .unwrap();
    assert_eq!(final_ids.slots[..3], partial[..3]);
    assert_eq!(final_ids.slots[3].key, partial[3].key);
    assert_eq!(final_ids.slots[4].runner_id, 6);
}

#[path = "../../../tests/support/sharing.rs"]
mod sharing;

#[path = "../../../tests/support/fixed.rs"]
mod smoke;
