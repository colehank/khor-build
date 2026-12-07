//! Real TLS/download/signature acceptance. The external Linux runner owns the
//! temporary CA, loopback HTTPS servers and fresh process environment. No
//! production client, trust policy or download implementation is replaced.
use super::*;
use crate::{ProfileRelay, SignedProfile};
use std::{fs, path::PathBuf};

const TOKEN: &str = "khor-private-https-control-relay-token";
const RELAY: &str = "http://127.0.0.1:19/";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    url: String,
    untrusted_url: String,
    body: PathBuf,
}
fn publish(case: &Case, signed: &SignedProfile) {
    let bytes = serde_json::to_vec(signed).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains(TOKEN));
    let next = case.body.with_extension("next");
    fs::write(&next, bytes).unwrap();
    fs::rename(next, &case.body).unwrap();
}

#[test]
#[ignore = "isolated Linux HTTPS acceptance; runner supplies private CA and real TLS servers"]
fn actual_https_signed_import_refresh_and_rejections_keep_the_original_owner() {
    let case: Case = serde_json::from_slice(
        &fs::read(std::env::var_os("KHOR_NETWORK_HTTPS_CASE").expect("private TLS case")).unwrap(),
    )
    .unwrap();
    for raw in [&case.url, &case.untrusted_url] {
        let url = reqwest::Url::parse(raw).unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        assert_eq!(url.path(), "/profile.json");
        assert!(url.port().is_some());
    }
    assert!(case.body.is_absolute());
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        crate::relay_prefs_path(root.path()),
        serde_json::to_vec(&serde_json::json!({
            "version": 1, "policy": policy,
            "relays": [{"url": RELAY, "token": TOKEN, "qad": 7842}],
            "revision": "network-https-initial"
        }))
        .unwrap(),
    )
    .unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "network-real-https", false).unwrap());
    let identity = node.device_str().to_owned();
    let active_revision = node.relay_plan.revision.clone();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut changes = node.session_revision.subscribe();
    let key = iroh::SecretKey::generate();
    let pin = key.public().to_string();
    let profile = NetworkProfile {
        version: 1,
        policy,
        relays: vec![ProfileRelay {
            url: RELAY.into(),
            qad: Some(7842),
        }],
        preferred: Some(RELAY.into()),
    };
    let first = SignedProfile::sign(1, profile.clone(), &key).unwrap();
    publish(&case, &first);
    let original = fs::read(crate::relay_prefs_path(root.path())).unwrap();
    let untrusted = rt.block_on(resident(
        node.clone(),
        Action::Import {
            input: case.untrusted_url.clone(),
            key: Some(pin.clone()),
        },
    ));
    assert_eq!(
        untrusted.unwrap_err(),
        khor_catalog::msg::bad_network_profile_download()
    );
    assert_eq!(
        fs::read(crate::relay_prefs_path(root.path())).unwrap(),
        original
    );
    assert!(!changes.has_changed().unwrap());

    let wrong_pin = iroh::SecretKey::generate().public().to_string();
    let refused = rt.block_on(resident(
        node.clone(),
        Action::Import {
            input: case.url.clone(),
            key: Some(wrong_pin),
        },
    ));
    assert_eq!(
        refused.unwrap_err(),
        khor_catalog::msg::bad_network_profile_signature()
    );
    assert_eq!(
        fs::read(crate::relay_prefs_path(root.path())).unwrap(),
        original
    );
    assert!(!changes.has_changed().unwrap());

    let imported = rt
        .block_on(resident(
            node.clone(),
            Action::Import {
                input: case.url.clone(),
                key: Some(pin.clone()),
            },
        ))
        .unwrap()
        .into_settings()
        .unwrap();
    assert_eq!(imported.profile, profile);
    let source = imported.source.as_ref().unwrap();
    assert_eq!(source.url, case.url);
    assert_eq!(source.public_key, pin);
    assert_eq!(source.revision, 1);
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();

    let mut next_profile = profile.clone();
    next_profile.relays[0].qad = Some(7843);
    let second = SignedProfile::sign(2, next_profile.clone(), &key).unwrap();
    publish(&case, &second);
    let refreshed = rt
        .block_on(resident(node.clone(), Action::Refresh))
        .unwrap()
        .into_settings()
        .unwrap();
    assert_eq!(refreshed.profile, next_profile);
    assert_eq!(refreshed.source.as_ref().unwrap().revision, 2);
    assert_eq!(refreshed.source.as_ref().unwrap().public_key, pin);
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    let accepted = fs::read(crate::relay_prefs_path(root.path())).unwrap();

    let mut same_revision_changed_profile = next_profile.clone();
    same_revision_changed_profile.relays[0].qad = Some(7844);
    let conflicting = SignedProfile::sign(2, same_revision_changed_profile, &key).unwrap();
    for signed in [&first, &conflicting] {
        publish(&case, signed);
        let refused = rt.block_on(resident(node.clone(), Action::Refresh));
        assert_eq!(
            refused.unwrap_err(),
            khor_catalog::msg::bad_network_profile_revision()
        );
        assert_eq!(
            fs::read(crate::relay_prefs_path(root.path())).unwrap(),
            accepted
        );
        assert!(!changes.has_changed().unwrap());
    }
    let mut tampered = second;
    tampered.revision = 3;
    publish(&case, &tampered);
    let refused = rt.block_on(resident(node.clone(), Action::Refresh));
    assert_eq!(
        refused.unwrap_err(),
        khor_catalog::msg::bad_network_profile_signature()
    );
    assert_eq!(
        fs::read(crate::relay_prefs_path(root.path())).unwrap(),
        accepted
    );
    assert!(!changes.has_changed().unwrap());
    let persisted = chosen_relays(root.path());
    assert_eq!(persisted.mine[0].token.as_deref(), Some(TOKEN));
    assert_eq!(persisted.source.as_ref().unwrap().revision, 2);
    assert_eq!(node.device_str(), identity);
    // This in-process fixture proves the existing Arc and cached bind plan.
    // Real resident IPC/live connections are covered by separate acceptance.
    assert_eq!(node.relay_plan.revision, active_revision);
    assert_eq!(node.relay_plan.mine[0].qad, Some(7842));
    assert!(!serde_json::to_string(&refreshed).unwrap().contains(TOKEN));
    assert!(!root.path().join(".khor/endpoint.json").exists());
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(crate::relay_prefs_path(root.path()))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    eprintln!(
        "NETWORK_HTTPS real_tls=true real_download=true signed_import=true pinned_refresh=true untrusted_ca_rejected=true wrong_key_and_tampering_rejected=true rollback_and_same_revision_conflict_rejected=true original_owner_and_cached_bind_plan_preserved=true local_token_retained=true persisted_mode_0600=true"
    );
}
