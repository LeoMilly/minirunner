use super::super::tests::Mock;
use super::*;
use crate::{Config, MemorySecretStore};
use serde_json::json;

fn fixture() -> Mock {
    let mut m = Mock::new();
    m.0["orgs"]["installations"][0]["account"]["id"] = json!(88);
    m.0["repos"]["repositories"][0]["id"] = json!(31);
    m
}

fn personal(m: &mut Mock) {
    let mut me = m.0["orgs"]["installations"][0].clone();
    me["id"] = json!(12);
    me["account"] = json!({"login":"alice","type":"User","id":7});
    me["permissions"]
        .as_object_mut()
        .unwrap()
        .remove("organization_administration");
    m.0["orgs"]["total_count"] = json!(2);
    m.0["orgs"]["installations"]
        .as_array_mut()
        .unwrap()
        .push(me);
    let mut own = m.0["repos"].clone();
    own["repositories"][0]["id"] = json!(32);
    own["repositories"][0]["full_name"] = json!("alice/site");
    m.0["personal"] = own;
}

fn connection(m: &Mock) -> Connection {
    Connection {
        session: Session::read(&m.candidate().key.secret, "acme-ci", 42).unwrap(),
        accounts: vec![],
        repos: vec![],
        choices: Choices::default(),
    }
}

#[test]
fn publisher_links_are_public_and_limited_to_the_reviewed_permissions() {
    let org = registration(Some("https://github.com/team-hq/")).unwrap();
    let me = registration(None).unwrap();
    assert!(org.starts_with("https://github.com/organizations/team-hq/settings/apps/new?"));
    assert!(me.starts_with("https://github.com/settings/apps/new?"));
    assert!(registration(Some("evil?public=false")).is_err());
    for url in [&org, &me] {
        for field in [
            "public=true",
            "webhook_active=false",
            "request_oauth_on_install=false",
            "actions=read",
            "metadata=read",
            "administration=write",
            "organization_administration=read",
            "variables=write",
        ] {
            assert!(url.contains(field));
        }
    }
    assert!(team_url("team-hq").unwrap().contains("public=false"));
}

#[tokio::test]
async fn pinned_public_client_is_checked_before_showing_the_code() {
    let m = fixture();
    let mut correct = App::parse("acme-ci").unwrap();
    assert_eq!(
        resolve(&m, &correct).await.unwrap(),
        (42, "Iv1.0123456789abcdef".into())
    );
    let mut saved = GithubConfig::default();
    assert!(correct.pin_saved_app(&saved).is_err());
    saved.device_public = true;
    saved.device_app = Some("acme-ci".into());
    saved.app_id = "43".into();
    correct.pin_saved_app(&saved).unwrap();
    assert_eq!(
        begin(&m, &correct, &AtomicBool::new(false), |_| panic!())
            .await
            .err()
            .as_deref(),
        Some(WRONG_APP)
    );
    let app = App::parse("acme-ci@Iv1.aaaaaaaaaaaaaaaa").unwrap();
    assert_eq!(
        begin(&m, &app, &AtomicBool::new(false), |_| panic!())
            .await
            .err()
            .as_deref(),
        Some(WRONG_APP)
    );
    let mut m = m;
    m.0["meta"]["permissions"]["contents"] = json!("write");
    let app = App::parse("https://github.com/apps/acme-ci/installations/new").unwrap();
    assert_eq!(
        begin(&m, &app, &AtomicBool::new(false), |_| panic!())
            .await
            .err()
            .as_deref(),
        Some(WRONG_APP)
    );
}

#[tokio::test]
async fn sign_in_before_install_and_refresh_selects_only_the_current_users_accounts() {
    let mut m = fixture();
    let orgs = m.0["orgs"].take();
    m.0["orgs"] = json!({"total_count":0,"installations":[]});
    let mut conn = begin(
        &m,
        &App::parse("acme-ci").unwrap(),
        &AtomicBool::new(false),
        |code| assert_eq!(code, "ABCD-1234"),
    )
    .await
    .unwrap();
    assert!(conn.choices().accounts.is_empty());
    assert_eq!(conn.choices().login, "alice");
    assert!(conn.load_account(&m, 0).await.is_err());
    m.0["orgs"] = orgs;
    personal(&mut m);
    conn.reload(&m).await.unwrap();
    assert_eq!(
        conn.choices().accounts,
        [("alice".into(), false), ("acme".into(), true)]
    );
    assert_eq!(conn.choices().selected, None);
    conn.load_account(&m, 0).await.unwrap();
    assert_eq!(conn.choices().repositories, ["alice/site"]);
    let personal = conn.verify(&m, &[0]).await.unwrap();
    assert_eq!(personal.ids(), ("42", "12".into()));
    assert_eq!(personal.plan().free_pool, Some(FreePool::for_owner(false)));
    conn.load_account(&m, 1).await.unwrap();
    assert_eq!(conn.choices().repositories, ["acme/site"]);
    let org = conn.verify(&m, &[0]).await.unwrap();
    assert_eq!(org.ids(), ("42", "11".into()));
    assert_eq!(org.plan().free_pool, Some(FreePool::for_owner(true)));
    m.0["orgs"]["installations"][1]["account"]["id"] = json!(999);
    conn.reload(&m).await.unwrap();
    assert_eq!(conn.choices().accounts, [("acme".into(), true)]);
    assert_eq!(conn.choices().selected, Some(0));
}

#[tokio::test]
async fn only_administered_active_private_repositories_can_be_selected() {
    let mut m = fixture();
    let mut records = vec![m.0["repos"]["repositories"][0].clone()];
    for (i, (key, value)) in [
        ("private", json!(false)),
        ("archived", json!(true)),
        ("disabled", json!(true)),
        ("visibility", json!("internal")),
        ("permissions", json!({"admin":false})),
    ]
    .into_iter()
    .enumerate()
    {
        let mut repo = records[0].clone();
        repo["id"] = json!(i + 50);
        repo["full_name"] = json!(format!("acme/skip-{i}"));
        repo[key] = value;
        records.push(repo);
    }
    m.0["repos"] = json!({"total_count":records.len(),"repositories":records});
    let mut conn = connection(&m);
    conn.reload(&m).await.unwrap();
    assert_eq!(conn.choices().repositories, ["acme/site"]);
    assert!(conn.verify(&m, &[]).await.is_err());
    assert!(conn.verify(&m, &[0, 0]).await.is_err());
    assert!(conn.verify(&m, &[1]).await.is_err());
    m.0["detail"] = records[0].clone();
    m.0["repos"]["repositories"][0]["permissions"] = Value::Null;
    assert!(conn.verify(&m, &[0]).await.is_ok());
    m.0["detail"]["id"] = json!(900);
    assert!(conn.verify(&m, &[0]).await.is_err());
}

#[tokio::test]
async fn changed_identity_scope_or_permission_blocks_completion() {
    let mut m = fixture();
    let mut conn = connection(&m);
    conn.reload(&m).await.unwrap();
    let clean = m.0.clone();
    for (path, value) in [
        ("/user/id", json!(55)),
        ("/meta/id", json!(99)),
        ("/orgs/installations/0/id", json!(19)),
        ("/orgs/installations/0/account/id", json!(89)),
        ("/orgs/installations/0/suspended_at", json!("yesterday")),
        ("/orgs/installations/0/repository_selection", json!("all")),
        ("/orgs/installations/0/permissions/variables", json!("read")),
        ("/repos/repositories/0/id", json!(33)),
        ("/repos/repositories/0/full_name", json!("other/site")),
        ("/repos/repositories/0/permissions/admin", json!(false)),
        ("/repos/repositories/0/visibility", json!("public")),
    ] {
        m.0 = clean.clone();
        *m.0.pointer_mut(path).unwrap() = value;
        assert!(conn.verify(&m, &[0]).await.is_err(), "{path}");
    }
}

#[tokio::test]
async fn saved_selection_cannot_expand_when_the_installation_grows_or_config_changes() {
    let mut m = fixture();
    let mut conn = connection(&m);
    conn.reload(&m).await.unwrap();
    let verified = conn.verify(&m, &[0]).await.unwrap();
    let mut config = Config::default();
    verified.apply(&mut config).unwrap();
    config.onboarding_completed = true;
    let store = MemorySecretStore::new();
    verified.persist(&store, &mut config, |_| Ok(())).unwrap();
    let g = &config.github;
    assert!(g.device_public && verified.public_app());
    let raw = toml::to_string(&config).unwrap();
    assert!(Config::parse(&raw).is_ok());
    assert!(!raw.contains("ghu_") && !raw.contains("ghr_") && !raw.contains("Iv1."));
    let read = || Key::saved(&store, g).unwrap();
    let mut added = m.0["repos"]["repositories"][0].clone();
    added["id"] = json!(75);
    added["full_name"] = json!("acme/other");
    m.0["repos"]["total_count"] = json!(2);
    m.0["repos"]["repositories"]
        .as_array_mut()
        .unwrap()
        .push(added);
    let candidate = Candidate {
        key: read(),
        installation_id: Some("11".into()),
        app_id: "42".into(),
    };
    let (_, plan) = inspect(&m, Selection::Exact(verified.plan()), &candidate)
        .await
        .unwrap();
    assert_eq!(plan.repositories, ["acme/site"]);
    let mut wider = plan.clone();
    wider.repositories.push("acme/other".into());
    assert!(inspect(&m, Selection::Exact(&wider), &candidate)
        .await
        .is_err());
    let mut forged = g.clone();
    forged.repositories = wider.repositories;
    assert!(current(&m, &forged, read(), |_, _| panic!(), now_unix())
        .await
        .is_err());
    let mut other = g.clone();
    other.device_public = false;
    assert!(current(&m, &other, read(), |_, _| panic!(), now_unix())
        .await
        .is_err());
    let mut refreshed = false;
    current(
        &m,
        g,
        read(),
        |_, next| {
            let s = Session::read(next, "acme-ci", 42).unwrap();
            assert!(s.grant.as_ref().unwrap().matches(g));
            refreshed = true;
            Ok(())
        },
        now_unix() + 28800,
    )
    .await
    .unwrap();
    assert!(refreshed);
    m.0["repos"]["repositories"][0]["id"] = json!(391);
    assert_eq!(
        current(&m, g, read(), |_, _| panic!(), now_unix())
            .await
            .err()
            .as_deref(),
        Some(STALE)
    );
}

#[tokio::test]
async fn multiple_pages_must_be_complete_and_distinct() {
    let mut m = fixture();
    let mut conn = connection(&m);
    let mut records = Vec::new();
    for i in 1..=101 {
        let mut repo = m.0["repos"]["repositories"][0].clone();
        repo["id"] = json!(i);
        repo["full_name"] = json!(format!("acme/r{i:03}"));
        records.push(repo);
    }
    let last = records.pop().unwrap();
    m.0["repos"] = json!({"total_count":101,"repositories":records});
    m.0["more"] = json!({"total_count":101,"repositories":[last]});
    conn.reload(&m).await.unwrap();
    assert_eq!(conn.choices().repositories.len(), 101);
    assert_eq!(
        conn.verify(&m, &[100]).await.unwrap().plan().repositories,
        ["acme/r101"]
    );
    m.0["more"]["total_count"] = json!(102);
    assert!(conn.reload(&m).await.is_err());
    assert_eq!(conn.choices().repositories.len(), 101);
    m.0["more"]["total_count"] = json!(101);
    m.0["more"]["repositories"][0]["id"] = json!(1);
    assert!(conn.reload(&m).await.is_err());
}
