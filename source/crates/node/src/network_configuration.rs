//! Import and persistence for a device's portable network profile.

use std::path::Path;

use khor_catalog::msg;
use serde::{Deserialize, Serialize};

use crate::{
    NetworkPolicy, NetworkProfile, Node, ProfileRelay, Relay, SignedProfile, chosen_relays,
};

const LIMIT: usize = 64 * 1024;

pub(crate) fn set_network_policy_at(
    root: &std::path::Path,
    policy: NetworkPolicy,
) -> Result<(), String> {
    policy.validate()?;
    let mut plan = chosen_relays(root);
    plan.only_mine = !policy.khor_relays && !policy.n0_relays;
    if plan.policy.as_ref() == Some(&policy) && !plan.invalid {
        return Ok(());
    }
    plan.policy = Some(policy);
    plan.preferred = plan.preferred.take().filter(|p| {
        let candidates = plan.relays();
        candidates.iter().any(|r| &r.url == p)
            || khor_net::endpoint::public_relay_urls(
                &candidates,
                plan.resolved_policy().n0_relays,
                false,
            )
            .contains(p)
    });
    plan.source = None;
    plan.save(root)
}

pub(crate) fn set_relays_at(
    root: &std::path::Path,
    entries: &[khor_net::endpoint::Relay],
    only_mine: bool,
) -> Result<Vec<String>, String> {
    let mut plan = chosen_relays(root);
    let stored = &plan.mine;
    let mut kept: Vec<khor_net::endpoint::Relay> = Vec::new();
    for entry in entries {
        let url = entry.url.trim();
        if url.is_empty() {
            continue;
        }
        let relay = khor_net::configuration::relay_url(url)?;
        if entry.qad == Some(0) {
            return Err(msg::not_a_relay_url(url));
        }
        if kept.iter().any(|have| {
            have.url
                .parse::<iroh::RelayUrl>()
                .ok()
                .is_some_and(|u| u == relay)
        }) {
            continue;
        }
        let was = stored.iter().find(|s| {
            s.url
                .parse::<iroh::RelayUrl>()
                .ok()
                .is_some_and(|u| u == relay)
        });
        let token = match entry.token.as_deref().map(str::trim) {
            Some("") => None,
            Some(t) => Some(t.to_string()),
            None => was.and_then(|s| s.token.clone()),
        };
        // What the server serves besides relaying stays with its url
        // the way the key does: the screen names relays by url only.
        kept.push(khor_net::endpoint::Relay {
            url: was.map_or_else(|| url.to_owned(), |r| r.url.clone()),
            token,
            qad: entry.qad.or(was.and_then(|s| s.qad)),
            pkarr: entry.pkarr.clone().or(was.and_then(|s| s.pkarr.clone())),
        });
    }
    // 「只用我自己那台」with no 自己那台 is the one combination that
    // reads like a choice and is not one: it leaves the machine with
    // no relay at all, reachable only where a hole punch lands.
    // Refused here rather than quietly downgraded, because a switch
    // that turns itself back off is a screen lying about its state.
    if plan.policy.is_none() && only_mine && kept.is_empty() {
        return Err(msg::relays_only_mine_needs_one().to_string());
    }
    if plan.policy.is_none() {
        plan.only_mine = only_mine;
    }
    if !plan
        .mine
        .iter()
        .map(|r| (&r.url, r.qad, &r.pkarr))
        .eq(kept.iter().map(|r| (&r.url, r.qad, &r.pkarr)))
    {
        plan.source = None;
    }
    plan.mine = kept;
    let relays = plan.relays();
    plan.preferred = plan.preferred.take().filter(|p| {
        relays.iter().any(|r| &r.url == p)
            || khor_net::endpoint::public_relay_urls(
                &relays,
                plan.resolved_policy().n0_relays,
                plan.policy.is_none(),
            )
            .contains(p)
    });
    plan.save(root)?;
    Ok(relays.into_iter().map(|r| r.url).collect())
}

pub(crate) fn set_preferred_relay_at(
    root: &std::path::Path,
    url: Option<&str>,
    allowed: &[String],
) -> Result<(), String> {
    let url = url.map(str::trim).filter(|u| !u.is_empty());
    if let Some(u) = url
        && !allowed.iter().any(|r| r == u)
    {
        return Err(msg::preferred_not_a_relay(u));
    }
    let mut plan = chosen_relays(root);
    plan.preferred = url.map(str::to_owned);
    plan.source = None;
    plan.save(root)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSource {
    pub url: String,
    pub public_key: String,
    pub revision: u64,
    signature: String,
}

impl Node {
    pub fn network_profile_source(&self) -> Option<ProfileSource> {
        self.relay_plan.source.clone()
    }

    pub fn network_profile(&self) -> NetworkProfile {
        profile_of(&self.relay_plan, self.hop_on())
    }

    pub fn import_network_profile(&self, text: &str) -> Result<(), String> {
        let profile = decode(text.as_bytes())?;
        self.store_network_profile(profile, None)
    }

    fn store_network_profile(
        &self,
        profile: NetworkProfile,
        source: Option<ProfileSource>,
    ) -> Result<(), String> {
        store_profile_at(
            self.root(),
            self.relay_plan.revision.clone(),
            profile,
            source,
        )
    }
}

pub(crate) fn profile_of(plan: &crate::RelayPlan, legacy_hop: bool) -> NetworkProfile {
    let mut policy = plan.editable_policy();
    if plan.policy.is_none() {
        policy.peer_relay = legacy_hop;
    }
    NetworkProfile {
        version: 1,
        policy,
        relays: plan
            .mine
            .iter()
            .map(|r| ProfileRelay {
                url: r.url.clone(),
                qad: r.qad,
            })
            .collect(),
        preferred: plan.preferred.clone(),
    }
}

pub(crate) fn store_profile_at(
    root: &Path,
    expected_revision: Option<String>,
    profile: NetworkProfile,
    source: Option<ProfileSource>,
) -> Result<(), String> {
    profile.validate()?;
    let mut plan = chosen_relays(root);
    if plan.revision != expected_revision {
        return Err(msg::network_profile_conflict().to_string());
    }
    if let (Some(new), Some(old)) = (&source, &plan.source)
        && new.public_key == old.public_key
    {
        if new.revision < old.revision
            || (new.revision == old.revision && new.signature != old.signature)
        {
            return Err(msg::bad_network_profile_revision().to_string());
        }
        if new == old {
            return Ok(());
        }
    }
    let mut relays = Vec::new();
    for relay in profile.relays {
        let url = khor_net::configuration::relay_url(&relay.url)?.to_string();
        let token = plan
            .mine
            .iter()
            .find(|r| {
                r.url
                    .parse::<iroh::RelayUrl>()
                    .ok()
                    .is_some_and(|u| u.as_str() == url)
            })
            .and_then(|r| r.token.clone());
        relays.push(Relay {
            url,
            token,
            qad: relay.qad,
            pkarr: None,
        });
    }
    plan.mine = relays;
    // Keep the spelling already used by the UI for this configured URL.
    plan.only_mine = !profile.policy.khor_relays && !profile.policy.n0_relays;
    plan.policy = Some(profile.policy);
    let candidates = plan.relays();
    let public =
        khor_net::endpoint::public_relay_urls(&candidates, plan.resolved_policy().n0_relays, false);
    plan.preferred = profile.preferred.and_then(|p| {
        let wanted = khor_net::configuration::relay_url(&p).ok()?;
        candidates
            .into_iter()
            .map(|r| r.url)
            .chain(public)
            .find(|r| r.parse::<iroh::RelayUrl>().ok().as_ref() == Some(&wanted))
    });
    plan.source = source;
    plan.save(root)
}

/// User-initiated fetch. A pinned source can update only the profile it
/// started with. Local settings are read again after the network await.
pub async fn import_profile_url(root: &Path, raw: &str, key: Option<&str>) -> Result<(), String> {
    crate::face_network::request(
        root,
        crate::face_network::Action::Import {
            input: raw.to_owned(),
            key: key.map(str::to_owned),
        },
    )
    .await?
    .into_settings()
    .map(|_| ())
}

pub async fn refresh_profile(root: &Path) -> Result<(), String> {
    crate::face_network::request(root, crate::face_network::Action::Refresh)
        .await?
        .into_settings()
        .map(|_| ())
}

pub(crate) async fn download_profile(
    raw: &str,
    key: Option<&str>,
) -> Result<(NetworkProfile, Option<ProfileSource>), String> {
    let invalid_url = || msg::bad_network_profile_source().to_string();
    let url = reqwest::Url::parse(raw).map_err(|_| invalid_url())?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid_url());
    }
    let pinned = key
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<iroh::PublicKey>()
                .map_err(|_| msg::bad_network_profile_signature().to_string())
        })
        .transpose()?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| msg::bad_network_profile_download().to_string())?;
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|_| msg::bad_network_profile_download().to_string())?;
    if !response.status().is_success() {
        return Err(msg::bad_network_profile_download().to_string());
    }
    let mut body = Vec::new();
    if response
        .content_length()
        .is_some_and(|len| len > LIMIT as u64)
    {
        return Err(msg::large_network_profile().to_string());
    }
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| msg::bad_network_profile_download().to_string())?
    {
        if body.len() + chunk.len() > LIMIT {
            return Err(msg::large_network_profile().to_string());
        }
        body.extend_from_slice(&chunk);
    }
    let (profile, source) = if let Some(pinned) = pinned {
        let signed: SignedProfile = decode(&body)?;
        signed.verify(&pinned)?;
        let source = ProfileSource {
            url: url.to_string(),
            public_key: pinned.to_string(),
            revision: signed.revision,
            signature: signed.signature,
        };
        (signed.profile, Some(source))
    } else {
        (decode(&body)?, None)
    };
    Ok((profile, source))
}

pub(crate) fn decode<T: serde::de::DeserializeOwned>(text: &[u8]) -> Result<T, String> {
    if text.len() > LIMIT {
        return Err(msg::large_network_profile().to_string());
    }
    serde_json::from_slice(text).map_err(|_| msg::bad_network_configuration().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NetworkPolicy, relay_prefs_path};

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".khor")).unwrap();
        dir
    }

    #[test]
    fn malformed_file_uses_no_public_providers() {
        let dir = fixture();
        let path = relay_prefs_path(dir.path());
        assert!(chosen_relays(dir.path()).resolved_policy().n0_relays);
        std::fs::write(&path, b"{\"version\":1,").unwrap();
        let plan = chosen_relays(dir.path());
        assert!(plan.invalid);
        assert!(plan.relays().is_empty());
        assert_eq!(plan.resolved_policy(), NetworkPolicy::self_hosted());
    }

    #[test]
    fn legacy_file_keeps_own_registry_and_relay_key() {
        let dir = fixture();
        std::fs::write(
            relay_prefs_path(dir.path()),
            br#"{
            "relays": [{"url": "https://relay.test", "qad": 7842,
                        "pkarr": "https://lookup.test/pkarr/", "token": "secret"}],
            "only_mine": true
        }"#,
        )
        .unwrap();
        let plan = chosen_relays(dir.path());
        assert!(!plan.resolved_policy().n0_lookup);
        assert!(plan.resolved_policy().advertised_relays);
        assert_eq!(plan.editable_policy().pkarr, ["https://lookup.test/pkarr"]);
        assert_eq!(plan.relays().len(), 1);
        assert_eq!(plan.mine[0].token.as_deref(), Some("secret"));
    }

    #[test]
    fn portable_profile_keeps_key_only_for_matching_relay_and_rejects_rollback() {
        let dir = fixture();
        let root = dir.path();
        std::fs::write(
            relay_prefs_path(root),
            br#"{"relays": [
            {"url": "https://relay.test", "token": "keep"},
            {"url": "https://removed.test", "token": "dropped"}
        ]}"#,
        )
        .unwrap();
        let node = Node::open(root.to_path_buf()).unwrap();
        let mut profile = node.network_profile();
        profile.policy = NetworkPolicy::self_hosted();
        profile.relays.truncate(1);
        profile.relays[0].url = "https://relay.test/".into();
        let source = ProfileSource {
            url: "https://profile.test/network.json".into(),
            public_key: "test-pin".into(),
            revision: 2,
            signature: "test-signature".into(),
        };
        node.store_network_profile(profile.clone(), Some(source.clone()))
            .unwrap();
        drop(node);

        let node = Node::open(root.to_path_buf()).unwrap();
        assert!(!node.hop_on() && !node.carry_on());
        assert_eq!(node.relay_plan.mine.len(), 1);
        assert_eq!(node.relay_plan.mine[0].token.as_deref(), Some("keep"));
        let exported = serde_json::to_string(&node.network_profile()).unwrap();
        assert!(!exported.contains("keep") && !exported.contains("dropped"));

        let mut rollback = source;
        rollback.revision = 1;
        assert!(node.store_network_profile(profile, Some(rollback)).is_err());
        assert_eq!(chosen_relays(root).source.unwrap().revision, 2);
    }
}
