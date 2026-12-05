//! Original foreground control files, one release link and separate filtered runs.
#![cfg(target_os = "linux")]

#[path = "../foreground_updates.rs"]
mod foreground_updates;

#[path = "../foreground_metadata_edits.rs"]
mod metadata_edits;

#[path = "../foreground_sessions.rs"]
mod foreground_sessions;

#[path = "../foreground_metadata.rs"]
mod foreground_metadata;

#[path = "../retired_directory_owner.rs"]
mod retired_directory;

#[path = "../foreground_tabs.rs"]
mod foreground_tabs;

#[path = "../foreground_join.rs"]
mod foreground_join;

#[path = "../console_owner.rs"]
mod console;

#[path = "../console_published_owner.rs"]
mod published;

#[path = "../command_tables.rs"]
mod command_tables;

#[path = "../foreground_directory.rs"]
mod foreground_directory;

#[path = "../published_content_owner.rs"]
mod published_content;

#[path = "../foreground_files.rs"]
mod foreground_files;

#[path = "../workspace_ownership_qualification.rs"]
mod workspace;

#[path = "../git_owner.rs"]
mod git_owner;

#[path = "../code_owner.rs"]
mod code_owner;

#[path = "../foreground_trust.rs"]
mod foreground_trust;

#[path = "../foreground_live.rs"]
mod foreground_live;

#[path = "../reach_owner.rs"]
mod original_reach_owner;

#[path = "../connections.rs"]
mod original_connections;

#[path = "../foreground_maintenance.rs"]
mod foreground_maintenance;

#[path = "../quota_owner.rs"]
mod original_maintenance_quota_owner;

#[path = "../legacy_import_owner.rs"]
mod original_maintenance_legacy_import_owner;

#[path = "../journal_report_owner.rs"]
mod original_maintenance_journal_report_owner;

#[path = "../machine_log_owner.rs"]
mod original_maintenance_machine_log_owner;

#[path = "../doctor_owner.rs"]
mod original_maintenance_doctor_owner;

#[path = "../web_borrow_owner.rs"]
mod original_borrow_owner;

#[path = "../foreground_modern_import.rs"]
mod foreground_modern_import;

#[path = "../import_owner.rs"]
mod original_modern_import_owner;

#[path = "../foreground_recovery.rs"]
mod foreground_recovery;

#[path = "../shared_cache_client.rs"]
mod shared_cache_client;

#[path = "../identity_owner_client.rs"]
mod identity_owner_client;

#[path = "../console_identity_owner.rs"]
mod console_identity_owner;
