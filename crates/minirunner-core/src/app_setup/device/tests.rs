//! Full device grant, installation review, rotation and failure modes.
//! These tests never open GitHub or use the system Keychain.
use super::super::{account, Verified};
use super::*;
use crate::{config::FreePool, Config, MemorySecretStore, SecretStore};
use serde_json::json;

const ID: &str = "Iv1.0123456789abcdef";
fn registration() -> Registration {
    Registration {
        owner: Owner::Organization("Acme".into()),
        github_auto: false,
        free_pool: Some(FreePool::for_owner(true)),
    }
}
fn challenge() -> Value {
    json!({"verification_uri":VERIFY_URL,"user_code":"ABCD-1234","device_code":"opaque-code","expires_in":900,"interval":1})
}

pub(super) struct Mock(pub(super) Value);
impl Mock {
    pub(super) fn new() -> Self {
        let p = registration().permissions();
        Self(json!({
            "user":{"id":7,"login":"alice"},
            "meta":{"id":42,"slug":"acme-ci","client_id":ID,"permissions":p},
            "orgs":{"total_count":1,"installations":[{
                "id":11,"app_id":42,"app_slug":"acme-ci","account":{"login":"acme","type":"Organization"},
                "suspended_at":null,"repository_selection":"selected","permissions":p
            }]},
            "repos":{"total_count":1,"repositories":[{"full_name":"acme/site","private":true,"visibility":"private","archived":false,"permissions":{"admin":true}}]},
            "grant":{"access_token":"ghu_example","refresh_token":"ghr_example","expires_in":28800,"refresh_token_expires_in":15552000,"token_type":"bearer"}
        }))
    }
    pub(super) fn candidate(&self) -> Candidate {
        let mut session = Session {
            slug: "acme-ci".into(),
            client: ID.into(),
            user: 7,
            app: 42,
            token: String::new(),
            refresh: String::new(),
            expires: 0,
            refresh_until: 0,
            grant: None,
        };
        session.ingest(self.0["grant"].clone(), now_unix()).unwrap();
        Candidate {
            app_id: "42".into(),
            installation_id: None,
            key: Key {
                secret: session.encoded().unwrap(),
                device_app: Some(session.slug.as_str().into()),
                from_store: false,
                device_public: false,
            },
        }
    }
}

#[async_trait::async_trait]
impl Api for Mock {
    async fn request(&self, path: &str, auth: &str, post: bool) -> Result<Value, String> {
        assert!(!post);
        assert_eq!(auth, "ghu_example");
        let key = match path {
            "/apps/acme-ci" => "meta",
            "/user" => "user",
            "/user/installations?per_page=100&page=1" => "orgs",
            "/user/installations/11/repositories?per_page=100&page=1" => "repos",
            "/user/installations/11/repositories?per_page=100&page=2" => "more",
            "/user/installations/12/repositories?per_page=100&page=1" => "personal",
            "/repos/acme/site" => "detail",
            _ => panic!("unexpected API request {path}"),
        };
        Ok(self.0[key].clone())
    }
}
#[async_trait::async_trait]
impl DeviceApi for Mock {
    async fn public_app(&self, slug: &str) -> Result<Value, String> {
        assert_eq!(slug, "acme-ci");
        Ok(self.0["meta"].clone())
    }
    async fn post(&self, path: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
        assert_eq!(fields[0], ("client_id", ID));
        if path == "device/code" {
            assert_eq!(fields.len(), 1);
            return Ok(challenge());
        }
        assert_eq!(path, "oauth/access_token");
        assert_eq!(fields.len(), 3);
        if fields[1].0 == "device_code" {
            assert_eq!(fields[1].1, "opaque-code");
            assert_eq!(
                fields[2],
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")
            );
        } else {
            assert_eq!(fields[1], ("grant_type", "refresh_token"));
            assert_eq!(fields[2], ("refresh_token", "ghr_example"));
        }
        Ok(self.0["grant"].clone())
    }
}

#[test]
fn only_github_app_paths_and_public_ids_are_accepted() {
    assert_eq!(
        App::parse("github.com/apps/Acme-CI").unwrap().slug,
        "acme-ci"
    );
    let app = App::parse("https://github.com/apps/Acme-CI/installations/new/").unwrap();
    assert_eq!(
        app.install_url(),
        "https://github.com/apps/acme-ci/installations/new"
    );
    assert_eq!(
        App::parse(&format!("acme-ci@{ID}"))
            .unwrap()
            .client
            .as_deref(),
        Some(ID)
    );
    for bad in [
        "",
        "../bad",
        "evil.dev",
        "https://github.com.evil/apps/ok",
        "https://github.com/apps/x?redirect=evil",
        "#x",
        "name/test",
        "-x",
        "a@ghu_bad",
        "x@Iv1.bad/secret",
    ] {
        assert!(App::parse(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn browser_only_sees_user_code_and_cancel_stops_polling() {
    let mut bad = challenge();
    bad["verification_uri"] = json!("https://other.invalid/login/device");
    assert!(Challenge::parse(bad).is_err());
    let mut grant = Challenge::parse(challenge()).unwrap();
    assert!(grant
        .pending(&json!({"error":"authorization_pending"}))
        .unwrap());
    assert!(grant.pending(&json!({"error":"slow_down"})).unwrap());
    assert_eq!(grant.interval, Duration::from_secs(6));
    assert_eq!(
        grant.pending(&json!({"error":"access_denied"})),
        Err(DENIED.into())
    );
    assert_eq!(
        grant.pending(&json!({"error":"expired_token"})),
        Err(EXPIRED.into())
    );
    let cancel = AtomicBool::new(false);
    let app = App::parse("acme-ci").unwrap();
    let err = authorize(&Mock::new(), &app, &registration(), &cancel, |code| {
        assert_eq!(code, "ABCD-1234");
        cancel.store(true, Ordering::Relaxed);
    })
    .await
    .err();
    assert_eq!(err.as_deref(), Some(DENIED));
}

#[tokio::test]
async fn approved_device_rotates_only_in_keychain_and_stale_review_never_restores_the_old_token() {
    let api = Mock::new();
    let reg = registration();
    let app = App::parse("acme-ci").unwrap();
    let candidate = authorize(&api, &app, &reg, &AtomicBool::new(false), |code| {
        assert_eq!(code, "ABCD-1234")
    })
    .await
    .unwrap();
    let (installation, plan) = inspect(&api, Selection::GitHub(&reg), &candidate)
        .await
        .unwrap();
    assert_eq!(installation, 11);
    assert_eq!(plan.repositories, vec!["acme/site"]);
    let mut reviewed = Verified {
        candidate,
        installation,
        plan,
        checked: Instant::now(),
    };
    let mut config = Config::default();
    reviewed.apply(&mut config).unwrap();
    config.onboarding_completed = true;
    let store = MemorySecretStore::new();
    reviewed.persist(&store, &mut config, |_| Ok(())).unwrap();
    let g = &config.github;
    assert_eq!(g.device_app.as_deref(), Some("acme-ci"));
    let slot = account(g);
    assert!(slot.starts_with("github_app_device:"));
    let raw = toml::to_string(&config).unwrap();
    assert!(Config::parse(&raw).is_ok());
    for value in ["ghr_", "ghu_", "opaque-code", ID, "ABCD-1234"] {
        assert!(!raw.contains(value));
    }
    let read = || Key::saved(&store, g).unwrap();
    let mut private_app = App::parse("acme-ci").unwrap();
    private_app.reuse_public_id(&read(), g);
    assert_eq!(private_app.client.as_deref(), Some(ID));
    let mut other = App::parse("different-app").unwrap();
    other.reuse_public_id(&read(), g);
    assert!(other.client.is_none());
    reviewed.candidate.key = read();
    let (token, expires) = current(
        &api,
        g,
        read(),
        |_, _| panic!("unexpected rotation"),
        now_unix(),
    )
    .await
    .unwrap();
    assert_eq!(token, "ghu_example");
    let mut api = api;
    api.0["grant"]["access_token"] = json!("ghu_fresh");
    api.0["grant"]["refresh_token"] = json!("ghr_fresh");
    let result = current(&api, g, read(), |_, _| Err("locked".into()), expires - 25).await;
    assert_eq!(result, Err("locked".into()));
    let (token, _) = current(
        &api,
        g,
        read(),
        |old, new| {
            assert!(old.contains("ghr_example") && new.contains("ghr_fresh"));
            store.set(&slot, new).unwrap();
            Ok(())
        },
        expires - 25,
    )
    .await
    .unwrap();
    assert_eq!(token, "ghu_fresh");
    assert!(reviewed
        .persist(&store, &mut config, |_| panic!("stale save"))
        .is_err());
    assert!(store.get(&slot).unwrap().unwrap().contains("ghr_fresh"));
}

#[tokio::test]
async fn every_grant_and_administrator_check_is_mandatory() {
    let mut candidate = Mock::new().candidate();
    let reg = registration();
    let check = async |api: &Mock| inspect(api, Selection::GitHub(&reg), &candidate).await;
    assert!(check(&Mock::new()).await.is_ok());
    for (path, value) in [
        ("/user/id", json!(9)),
        ("/meta/slug", json!("other")),
        ("/meta/permissions/actions", json!("write")),
        ("/meta/client_id", json!("Iv1.9876543210123")),
        ("/orgs/total_count", json!(3)),
        ("/orgs/installations/0/repository_selection", json!("all")),
        ("/orgs/installations/0/suspended_at", json!("2026-01-01")),
        ("/orgs/installations/0/account/login", json!("elsewhere")),
        ("/orgs/installations/0/account/type", json!("User")),
        ("/orgs/installations/0/app_id", json!(111)),
        ("/orgs/installations/0/permissions/variables", json!("read")),
        ("/repos/repositories/0/permissions/admin", json!(false)),
        ("/repos/repositories/0/full_name", json!("other/site")),
        ("/repos/repositories/0/visibility", json!("internal")),
        ("/repos/repositories/0/private", json!(false)),
        ("/repos/repositories/0/archived", json!(true)),
    ] {
        let mut api = Mock::new();
        *api.0.pointer_mut(path).unwrap() = value;
        assert!(check(&api).await.is_err(), "{path}");
    }
    candidate.installation_id = Some("33".into());
    assert!(inspect(&Mock::new(), Selection::GitHub(&reg), &candidate)
        .await
        .is_err());
}
