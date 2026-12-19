//! Reading a catalog or opening a preview must not install the registry entry.
//! Explicit creation and recovery continue to use the ordinary launch policy.
use super::{AgentSpec, Node, native_history_agent, stored};
use khor_acp::{SessionCatalog, session_catalog::CatalogProbe};
use serde_json::{Value, json};

pub(crate) const LOGIN: &str = "Sign in to the agent on the execution machine and refresh";
const VERSION: &str = "The agent requires a different ACP protocol version";
const REFUSED: &str = "The agent refused or disconnected during the history request";

/// A launcher can echo its command line or environment in stderr or an ACP
/// error. Persist and send only the typed category across the machine boundary.
pub(crate) fn public_refusal(error: khor_acp::Refusal) -> String {
    match error {
        khor_acp::Refusal::Login(_) => LOGIN,
        khor_acp::Refusal::Version(_) => VERSION,
        khor_acp::Refusal::Wont(_) => REFUSED,
    }
    .to_owned()
}

fn registry_runner(spec: &AgentSpec) -> bool {
    !matches!(spec.origin, Some(khor_sync::agents::Origin::Builtin { .. }))
        && spec.command == "npx"
        && spec.args.first().is_some_and(|arg| arg == "-y")
        && (native_history_agent(spec).is_some()
            || crate::agent_registry::KNOWN.iter().any(|known| {
                known
                    .spec()
                    .is_some_and(|known| known.command == spec.command && known.args == spec.args)
            }))
}

fn read_only_command(spec: &AgentSpec, launch: String) -> Result<String, String> {
    if !registry_runner(spec) {
        return Ok(launch);
    }
    let mut command: Value = serde_json::from_str(&launch).map_err(|e| e.to_string())?;
    let args = command["args"]
        .as_array_mut()
        .ok_or("Invalid adapter arguments")?;
    // Node::agent_launch can prepend npm options. Keep the execution path,
    // environment, platform omissions and the provider's own arguments.
    let yes = args
        .iter()
        .position(|arg| arg == "-y")
        .ok_or("Invalid registry command")?;
    args[yes] = json!("--no");
    args.retain(|arg| arg != "--prefer-offline");
    args.insert(0, json!("--offline"));
    serde_json::to_string(&command).map_err(|e| e.to_string())
}

pub(crate) fn history_command(root: &std::path::Path, spec: &AgentSpec) -> Result<String, String> {
    let command = Node::agent_launch_on(spec, Node::user_path(), root)
        .map_err(|_| "The agent launcher is unavailable on the execution machine")?;
    read_only_command(spec, command)
}

async fn local_catalog(node: &Node, native: &'static str) -> Result<SessionCatalog, String> {
    let root = node.root().to_path_buf();
    tokio::task::spawn_blocking(move || stored::catalog(&root, native))
        .await
        .map_err(|e| e.to_string())?
}

pub(super) struct Discovery {
    pub catalog: SessionCatalog,
    pub verified_adapter: bool,
}

impl Discovery {
    async fn local(node: &Node, native: &'static str) -> Result<Self, String> {
        Ok(Self {
            catalog: local_catalog(node, native).await?,
            verified_adapter: false,
        })
    }

    pub async fn list(node: &Node, spec: &AgentSpec) -> Result<Self, String> {
        let command = history_command(node.root(), spec);
        let native = native_history_agent(spec);
        if let Some(provider) = native
            && (command.is_err() || super::exclusive::program(provider).is_none())
        {
            return Self::local(node, provider).await;
        }
        let probe = tokio::time::timeout(
            std::time::Duration::from_secs(28),
            khor_acp::session_catalog::probe_catalog(&command?, None),
        )
        .await
        .map_err(|_| "The agent did not finish listing within 28 seconds".to_owned())?;
        Self::from_probe(node, spec, probe).await
    }

    /// Only a pre-initialize unavailable transport can use a qualified local
    /// reader. Authentication/version refusals and every post-handshake error
    /// remain errors, even if the same home has readable native history.
    pub(super) async fn from_probe(
        node: &Node,
        spec: &AgentSpec,
        probe: Result<CatalogProbe, khor_acp::Refusal>,
    ) -> Result<Self, String> {
        match probe.map_err(public_refusal)? {
            CatalogProbe::Unavailable(error) => {
                // A native CLI can be installed yet fail before a handshake,
                // just as a cold npx cache can have no adapter executable.
                // Qualification comes from the exact launch, never its label.
                if let Some(provider) = native_history_agent(spec)
                    .filter(|_| matches!(&error, khor_acp::Refusal::Wont(_)))
                {
                    let local = Self::local(node, provider).await?;
                    if !local.catalog.sessions.is_empty() {
                        return Ok(local);
                    }
                }
                Err(public_refusal(error))
            }
            CatalogProbe::Available {
                mut catalog,
                agent_name,
                agent_version,
            } => {
                if let Some(khor_sync::agents::Origin::Builtin { id }) = &spec.origin
                    && let Some((provider, _)) = crate::agent_registry::shim(id)
                {
                    if agent_name.as_deref() != Some(format!("khor-{provider}").as_str())
                        || agent_version.as_deref() != Some(crate::agent_registry::ADAPTER_VERSION)
                    {
                        return Err("The installed Khor adapter does not match this release".into());
                    }
                    // The in-process version contract qualifies execution;
                    // the provider's native store supplies discovery only.
                    let native = local_catalog(node, provider).await?;
                    catalog.sessions = native.sessions;
                    catalog.conflicts = native.conflicts;
                    catalog.capabilities.list = true;
                    return Ok(Self {
                        catalog,
                        verified_adapter: true,
                    });
                }
                // ACP is authoritative about membership. DSH 0.2.1-rc.5
                // lists no titles; join only unique rows from this profile.
                if native_history_agent(spec) == Some("dsh")
                    && !catalog.sessions.is_empty()
                    && let Ok(local) = local_catalog(node, "dsh").await
                {
                    stored::fill_titles(&mut catalog, local);
                }
                let verified_adapter = match (agent_name, agent_version) {
                    (Some(name), Some(version)) if native_history_agent(spec) == Some("dsh") => {
                        name == "deepseek-harness-acp" && version == "0.0.1"
                    }
                    (Some(name), Some(version)) if registry_runner(spec) => spec
                        .args
                        .get(1)
                        .is_some_and(|pin| pin == &format!("{name}@{version}")),
                    _ => false,
                };
                Ok(Self {
                    catalog,
                    verified_adapter,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_import_refusals_do_not_publish_private_command_arguments() {
        use khor_acp::Refusal;
        for (error, reason) in [
            (Refusal::Login("private authenticator output".into()), LOGIN),
            (Refusal::Version("private launcher output".into()), VERSION),
            (Refusal::Wont("--key private".into()), REFUSED),
        ] {
            assert_eq!(public_refusal(error), reason);
        }
    }

    #[test]
    fn catalog_and_preview_cannot_install_a_registry_package() {
        let spec = crate::agent_registry::Known::find("codex-acp")
            .unwrap()
            .spec()
            .unwrap();
        let launch = json!({"command":"npx","args":["--omit=optional","--prefer-offline","-y",spec.args[1]],"env":{"CODEX_PATH":"fixed"}});
        let result: Value =
            serde_json::from_str(&read_only_command(&spec, launch.to_string()).unwrap()).unwrap();
        assert_eq!(
            result["args"],
            json!(["--offline", "--omit=optional", "--no", spec.args[1]])
        );
        assert_eq!(result["env"], launch["env"]);
        let custom = AgentSpec::from_argv(&["tool".into(), "-y".into()]).unwrap();
        let input = json!({"command":"tool","args":["-y"]}).to_string();
        assert_eq!(read_only_command(&custom, input.clone()).unwrap(), input);
    }
}
