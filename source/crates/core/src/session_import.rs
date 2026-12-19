//! Session import contracts shared by the execution owner and every client.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ImportIntent {
    Import,
    Fork,
}

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionImportAction {
    Read,
    Inventory,
    Refresh {
        agent: String,
    },
    /// Observe a source without resuming it or acquiring its execution slot.
    Observe {
        agent: String,
        native_id: String,
    },
    /// Read history without publishing a session on Khor's list.
    Preview {
        agent: String,
        native_id: String,
    },
    /// Refresh a previously admitted read-only observation on its source home.
    Follow {
        id: String,
    },
    Apply {
        agent: String,
        native_id: String,
        intent: ImportIntent,
        token: String,
    },
}

#[derive(Clone, Debug, Deserialize, ts_rs::TS)]
pub struct ImportAgent {
    pub agent: String,
    #[ts(type = "number | null")]
    pub at_ms: Option<i64>,
    /// unasked, cannot, sessions, or failed; never collapse these to an empty list.
    pub status: String,
    pub reason: Option<String>,
    pub load: bool,
    pub resume: bool,
    pub fork: bool,
    pub archive: bool,
    #[serde(default)]
    pub read: bool,
    /// Execution-home registration provenance: builtin, registry, custom or legacy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
    /// Version reported by a successful initialization, if supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    /// Presence, vendor version, history and sign-in are independent facts.
    /// Absence of a field means there was no authoritative answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cli: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cli_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub desktop: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub history: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub authenticated: Option<bool>,
    /// An initialized ACP endpoint can receive session/new. Login can still be required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub create: Option<bool>,
    /// The source negotiated session/close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub release: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, ts_rs::TS)]
pub struct ImportRow {
    pub agent: String,
    pub native_id: String,
    pub title: String,
    pub cwd: String,
    pub updated_at: Option<String>,
    pub intent: Option<ImportIntent>,
    /// A stable reason code, localized by the face.
    pub reason: Option<String>,
    /// Positive source-owned lifecycle evidence; omission from an older home
    /// is unknown, never permission to resume an external writer.
    #[serde(default)]
    pub execution: Option<crate::recovery::RecoveryExecution>,
    /// Already on this home's Khor list. Opening it must not create a copy.
    #[serde(default)]
    pub existing_id: Option<String>,
    /// Skip automatic excerpts when the first read must unpack a cold history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview_on_demand: Option<bool>,
    /// Only an explicit true grants selection. Older homes cannot confirm a writable import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub takeover: Option<bool>,
    /// The existing logical row was saved as a read-only observation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub legacy_readonly: Option<bool>,
    /// A qualified read-only route is available independently of takeover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub preview: Option<bool>,
}

// Compact MessagePack encodes a derived struct by position. Older owners
// still send the original positional prefix above. Send a named map in the
// other direction so a missing optional fact never shifts a later field
// and an older reader can ignore additions. Exhaustive destructuring makes
// omissions a compile error when a catalog gains a new field.
macro_rules! named_catalog_row {
    ($ty:ident, [$($required:ident),*], [$($optional:ident),*]) => {
        impl Serialize for $ty {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                let Self { $($required,)* $($optional,)* } = self;
                let mut map = serializer.serialize_map(None)?;
                $(map.serialize_entry(stringify!($required), $required)?;)*
                $(if let Some(value) = $optional {
                    map.serialize_entry(stringify!($optional),value)?;
                })*
                map.end()
            }
        }
    };
}

named_catalog_row!(
    ImportAgent,
    [
        agent, at_ms, status, reason, load, resume, fork, archive, read
    ],
    [
        source,
        version,
        cli,
        cli_version,
        desktop,
        history,
        authenticated,
        create,
        release
    ]
);
named_catalog_row!(
    ImportRow,
    [
        agent,
        native_id,
        title,
        cwd,
        updated_at,
        intent,
        reason,
        execution,
        existing_id
    ],
    [preview_on_demand, takeover, legacy_readonly, preview]
);

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct ImportCatalog {
    pub home: String,
    #[ts(type = "number")]
    pub at_ms: i64,
    pub agents: Vec<ImportAgent>,
    pub rows: Vec<ImportRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionImportReply {
    Previewed {
        home: String,
        id: String,
        locator: String,
    },
    Inventory {
        home: String,
        value: AgentFleet,
    },
    Observed {
        home: String,
        id: String,
        changed: bool,
    },
    Catalog {
        value: ImportCatalog,
    },
    Imported {
        home: String,
        id: String,
        intent: ImportIntent,
    },
}

/// Installation facts are owned by the selected machine, not by its viewer.
#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct FleetAgent {
    pub id: String,
    pub name: String,
    pub program: Option<String>,
    pub config: Option<String>,
    pub road: Option<String>,
    pub said: Option<String>,
    pub capabilities: Vec<String>,
    pub registry: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, ts_rs::TS)]
pub struct AgentFleet {
    pub runner: Option<String>,
    pub agents: Vec<FleetAgent>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_import_catalog_can_cross_rc43_and_sparse_current_messagepack() {
        #[derive(Serialize, Deserialize)]
        struct OldAgent {
            agent: String,
            at_ms: Option<i64>,
            status: String,
            reason: Option<String>,
            load: bool,
            resume: bool,
            fork: bool,
            archive: bool,
            read: bool,
        }
        #[derive(Serialize, Deserialize)]
        struct OldRow {
            agent: String,
            native_id: String,
            title: String,
            cwd: String,
            updated_at: Option<String>,
            intent: Option<ImportIntent>,
            reason: Option<String>,
            execution: Option<crate::recovery::RecoveryExecution>,
            existing_id: Option<String>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            preview_on_demand: Option<bool>,
        }
        let agent = OldAgent {
            agent: "old".into(),
            at_ms: None,
            status: "sessions".into(),
            reason: None,
            load: true,
            resume: false,
            fork: false,
            archive: false,
            read: true,
        };
        let row = OldRow {
            agent: "old".into(),
            native_id: "original".into(),
            title: "name".into(),
            cwd: "work".into(),
            updated_at: None,
            intent: Some(ImportIntent::Import),
            reason: None,
            execution: None,
            existing_id: None,
            preview_on_demand: None,
        };
        let mut agent: ImportAgent =
            rmp_serde::from_slice(&rmp_serde::to_vec(&agent).unwrap()).unwrap();
        let mut row: ImportRow = rmp_serde::from_slice(&rmp_serde::to_vec(&row).unwrap()).unwrap();
        assert_eq!(row.takeover, None);
        assert!(agent.load && agent.read);
        agent.source = Some("builtin".into());
        agent.authenticated = Some(false);
        row.takeover = Some(false);
        row.preview = Some(true);
        let bytes = rmp_serde::to_vec(&agent).unwrap();
        let old: OldAgent = rmp_serde::from_slice(&bytes).unwrap();
        assert!(old.read && old.load && old.agent == "old");
        let new: ImportAgent = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(new.authenticated, Some(false));
        assert_eq!(new.cli, None);
        let bytes = rmp_serde::to_vec(&row).unwrap();
        let old: OldRow = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(old.native_id, "original");
        let new: ImportRow = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(new.preview, Some(true));
        assert_eq!(new.takeover, Some(false));
        assert_eq!(new.legacy_readonly, None);
        assert_eq!(new.preview_on_demand, None);
    }
}
