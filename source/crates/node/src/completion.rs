//! The original completion inputs, in their original Node order.
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Rows {
    pub devices: Vec<Device>,
    pub sessions: Vec<Session>,
    pub machine: Option<String>,
}

impl Rows {
    pub fn from_node_rows(
        (devices, sessions, machine): (
            Vec<khor_sync::devices::DeviceInfo>,
            Vec<crate::SessionView>,
            Option<String>,
        ),
    ) -> Self {
        Self {
            devices: devices
                .into_iter()
                .map(|d| Device {
                    id: d.id,
                    name: d.name,
                })
                .collect(),
            sessions: sessions
                .into_iter()
                .map(|v| Session {
                    id: v.session.id.0,
                    title: v.session.title,
                })
                .collect(),
            machine,
        }
    }
}
