//! Node checks use the identity owner; client software keeps its original source.
use crate::{Node, doctor, ipc};
use std::{path::Path, sync::Arc};

pub async fn checklist(
    root: &Path,
    node: Option<&Arc<Node>>,
) -> Result<Vec<doctor::Check>, String> {
    if let Some(node) = node {
        if node.resident_runtime.get().is_some() {
            node.require_serving()?;
        }
        let (mut checks, client) = tokio::join!(
            doctor::owned(node.clone(), false),
            doctor::client(node.hosts())
        );
        checks.extend(client);
        order(&mut checks);
        return Ok(checks);
    }
    if let Some(checks) = on_resident(root).await? {
        return Ok(checks);
    }
    let node = Arc::new(Node::open_async(root.to_owned()).await?);
    Ok(legacy(node).await)
}

pub fn legacy(node: Arc<Node>) -> impl std::future::Future<Output = Vec<doctor::Check>> + Send {
    doctor::owned(node, true)
}

/// None is the original compatibility constructor, before any request ran.
pub async fn on_resident(root: &Path) -> Result<Option<Vec<doctor::Check>>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    if let Some(target) = crate::link::doctor_target(root).await? {
        let (reply, client) = tokio::join!(
            target.send(ipc::Op::FaceDoctor),
            doctor::client(target.hosts())
        );
        let (mut checks, hosts) = match reply? {
            ipc::Reply::FaceDoctor { checks, hosts } => (checks, hosts),
            ipc::Reply::Refused { why } => return Err(why),
            other => {
                return Err(khor_catalog::msg::serve_non_answer(format_args!(
                    "{other:?}"
                )));
            }
        };
        if hosts != target.hosts()
            || checks
                .iter()
                .any(|c| doctor::CLIENT_KEYS.contains(&c.key.as_str()))
        {
            return Err(khor_catalog::msg::serve_non_answer(
                "doctor owner scope changed",
            ));
        }
        checks.extend(client);
        order(&mut checks);
        return Ok(Some(checks));
    }
    Ok(None)
}

fn order(checks: &mut [doctor::Check]) {
    checks.sort_by_key(|c| {
        doctor::KEYS
            .iter()
            .position(|k| *k == c.key)
            .unwrap_or(usize::MAX)
    });
}
fn pending(why: impl std::fmt::Display) -> String {
    format!("{}: {why}", khor_catalog::msg::storage_io_write_pending())
}
pub async fn fix(root: &Path, node: Option<&Arc<Node>>, key: &str) -> Result<String, String> {
    doctor::validate_fix(key)?;
    if let Some(node) = node {
        if node.resident_runtime.get().is_some() {
            node.require_serving()?;
        }
        let operation = doctor::remedy(node.clone(), key);
        if node.current_ears().is_some() {
            let by =
                crate::deadline::earlier(Some(tokio::time::Instant::now() + ipc::DEADLINE_FAR))
                    .expect("a resident remedy supplies its deadline");
            return crate::deadline::scope(by, crate::deadline::wait(Some(by), operation))
                .await
                .map_err(|_| pending(""))?;
        }
        return operation.await;
    }
    if let Some(said) = fix_on_resident(root, key).await? {
        return Ok(said);
    }
    let node = Arc::new(Node::open_async(root.to_owned()).await?);
    doctor::remedy(node, key).await
}

pub async fn fix_on_resident(root: &Path, key: &str) -> Result<Option<String>, String> {
    doctor::validate_fix(key)?;
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    if let Some(target) = crate::link::doctor_target(root).await? {
        return match target
            .send(ipc::Op::FaceDoctorFix {
                key: key.to_owned(),
            })
            .await
            .map_err(pending)?
        {
            ipc::Reply::FaceDoctorFixed { said } => Ok(Some(said)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(pending(khor_catalog::msg::serve_non_answer(format_args!(
                "{other:?}"
            )))),
        };
    }
    Ok(None)
}
