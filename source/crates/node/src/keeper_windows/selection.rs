//! The durable pointer is separate from image preparation and actual readiness.
use super::{Fingerprint, Prepared};
use crate::runtime_image::{self, ResidentImages};
use khor_runtime::Store;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const STATE_LIMIT: u64 = 16 * 1024;
const STATE_FILE: &str = "resident-selection.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selected {
    installation: Fingerprint,
    images: ResidentImages,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema: u8,
    ready: Option<Selected>,
    previous: Option<Selected>,
    pending: Option<Selected>,
    rejected: Option<Fingerprint>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            schema: 1,
            ready: None,
            previous: None,
            pending: None,
            rejected: None,
        }
    }
}

impl State {
    fn ids(&self) -> BTreeSet<String> {
        [
            self.ready.as_ref(),
            self.previous.as_ref(),
            self.pending.as_ref(),
        ]
        .into_iter()
        .flatten()
        .flat_map(|record| record.images.ids().map(str::to_owned))
        .collect()
    }
}

pub(super) struct Selection {
    store: Store,
    state: State,
    _supervisor: File,
}

impl Selection {
    pub(super) fn open(root: &Path) -> Result<Option<Self>, String> {
        std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
        Self::try_at(runtime_image::resident_store(root)?)
    }

    #[cfg(test)]
    fn at(store: Store) -> Result<Self, String> {
        Self::try_at(store)?.ok_or_else(|| "resident is already supervised".into())
    }

    fn try_at(store: Store) -> Result<Option<Self>, String> {
        let lock = store.directory().join("supervisor");
        if let Ok(metadata) = std::fs::symlink_metadata(&lock)
            && !metadata.is_file()
        {
            return Err("resident supervisor lock is not a regular file".into());
        }
        let supervisor = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)
            .map_err(|error| error.to_string())?;
        match khor_runtime::file_lock::try_lock(&supervisor) {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(format!("resident supervisor lock is unavailable: {error}"));
            }
        }
        let mut state = Self::read_state(&store)?;
        // A replacement that had not committed readiness must not become the
        // durable default just because its supervising process disappeared.
        if let Some(pending) = state.pending.take()
            && state.ready.is_some()
        {
            state.rejected = Some(pending.installation);
        }
        Ok(Some(Self {
            store,
            state,
            _supervisor: supervisor,
        }))
    }

    fn read_state(store: &Store) -> Result<State, String> {
        let path = store.directory().join(STATE_FILE);
        let state = match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                let mut bytes = Vec::new();
                File::open(&path)
                    .map_err(|error| error.to_string())?
                    .take(STATE_LIMIT + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| error.to_string())?;
                if bytes.len() as u64 > STATE_LIMIT {
                    return Err("saved resident selection exceeds its byte limit".into());
                }
                serde_json::from_slice::<State>(&bytes).map_err(|error| error.to_string())?
            }
            Ok(_) => return Err("saved resident selection is not a regular file".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(error) => return Err(error.to_string()),
        };
        if state.schema != 1
            || (state.previous.is_some() && state.ready.is_none())
            || state.ids().iter().any(|id| !valid_id(id))
        {
            return Err("saved resident selection has an unsupported schema or identity".into());
        }
        Ok(state)
    }

    pub(super) fn confirmed_program(root: &Path, program: &Path) -> Result<bool, String> {
        let store = runtime_image::resident_store(root)?;
        Self::confirmed_in(&store, program)
    }

    fn confirmed_in(store: &Store, program: &Path) -> Result<bool, String> {
        let lock = store.directory().join("supervisor");
        match std::fs::symlink_metadata(&lock) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Err("resident supervisor lock is not a regular file".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.to_string()),
        }
        let supervisor = OpenOptions::new()
            .read(true)
            .write(true)
            .open(lock)
            .map_err(|error| error.to_string())?;
        match khor_runtime::file_lock::try_lock(&supervisor) {
            Ok(()) => return Ok(false),
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(error)) => return Err(error.to_string()),
        }
        let state = Self::read_state(store)?;
        if state.pending.is_some() {
            return Ok(false);
        }
        let Some(ready) = state.ready else {
            return Ok(false);
        };
        let Some(image) = Store::image_for_program(program).map_err(|error| error.to_string())?
        else {
            return Ok(false);
        };
        let (id, role) = ready.images.resident();
        Ok(image.role() == role && image.id().map_err(|error| error.to_string())? == id)
    }

    pub(super) fn initial_with_legacy(
        &mut self,
        watched: &Path,
        legacy: Option<&Path>,
    ) -> Result<(Prepared, Option<Prepared>), String> {
        if self.state.ready.is_none()
            && let Some(source) = legacy
        {
            let installation =
                super::fingerprint(source).ok_or("legacy fallback identity is unavailable")?;
            let cli = runtime_image::legacy_resident(source, watched)?;
            // This is pending, never a fabricated ready predecessor. The
            // ordinary child loop must first obtain authenticated readiness.
            let active = self.stage(Prepared {
                cli,
                server: None,
                installation,
            })?;
            return Ok((active, None));
        }
        self.initial(watched)
    }

    fn restore_saved<T>(
        &mut self,
        mut restore: impl FnMut(&Store, &Selected) -> Result<T, String>,
    ) -> Result<Option<(T, Option<T>)>, String> {
        if let Some(ready) = self.state.ready.clone() {
            let active = match restore(&self.store, &ready) {
                Ok(active) => active,
                Err(error) => {
                    let fallback = self.state.previous.clone().ok_or_else(|| error.clone())?;
                    let active = restore(&self.store, &fallback)
                        .map_err(|fallback_error| format!("saved resident is unavailable: {error}; previous runtime: {fallback_error}"))?;
                    let mut next = self.state.clone();
                    next.ready = Some(fallback);
                    next.previous = None;
                    next.rejected = Some(ready.installation);
                    self.persist(next)?;
                    eprintln!("saved resident is unavailable; restoring previous runtime: {error}");
                    return Ok(Some((active, None)));
                }
            };
            let previous = match self
                .state
                .previous
                .as_ref()
                .map(|record| restore(&self.store, record))
                .transpose()
            {
                Ok(previous) => previous,
                Err(error) => {
                    // Keep the record and recovery pins for diagnosis or
                    // repair. An unusable fallback must not stop a valid
                    // current runtime, and is never eligible for execution.
                    eprintln!(
                        "saved previous resident is unavailable; retaining the verified current runtime: {error}"
                    );
                    None
                }
            };
            self.persist(self.state.clone())?;
            return Ok(Some((active, previous)));
        }
        Ok(None)
    }

    pub(super) fn initial(
        &mut self,
        watched: &Path,
    ) -> Result<(Prepared, Option<Prepared>), String> {
        let restored = self.restore_saved(|store, selected| {
            let (cli, server) = runtime_image::restore_resident(store, &selected.images, watched)?;
            Ok(Prepared {
                cli,
                server,
                installation: selected.installation.clone(),
            })
        })?;
        if let Some((active, previous)) = restored {
            let current = super::fingerprint(watched);
            if current.is_some()
                && current.as_ref() != Some(&active.installation)
                && current.as_ref() != self.state.rejected.as_ref()
            {
                match Prepared::at(watched).and_then(|candidate| self.stage(candidate)) {
                    Ok(candidate) => return Ok((candidate, Some(active))),
                    Err(error) => eprintln!(
                        "resident startup update deferred; retaining saved runtime: {error}"
                    ),
                }
            }
            return Ok((active, previous));
        }
        let active = self.stage(Prepared::at(watched)?)?;
        Ok((active, None))
    }

    pub(super) fn rejected(&self) -> Option<Fingerprint> {
        self.state.rejected.clone()
    }

    pub(super) fn collect(&self) -> Result<(), String> {
        self.store
            .collect()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    pub(super) fn stage(&mut self, prepared: Prepared) -> Result<Prepared, String> {
        let (cli, server, images) =
            runtime_image::snapshot_resident(&prepared.cli, prepared.server.as_ref(), &self.store)?;
        let mut next = self.state.clone();
        next.pending = Some(Selected {
            installation: prepared.installation.clone(),
            images,
        });
        if next.ready.is_none() {
            // A manual retry of a first installation has no previous ready
            // version. It still must complete the ordinary readiness budget.
            next.rejected = None;
        }
        self.persist(next)?;
        Ok(Prepared {
            cli,
            server,
            installation: prepared.installation,
        })
    }

    pub(super) fn confirm(&mut self) -> Result<(), String> {
        let mut next = self.state.clone();
        let Some(pending) = next.pending.take() else {
            return Ok(());
        };
        next.previous = next.ready.replace(pending);
        next.rejected = None;
        self.persist(next)
    }

    pub(super) fn failed(&mut self, installation: &Fingerprint) -> Result<(), String> {
        let mut next = self.state.clone();
        next.rejected = Some(installation.clone());
        if next.pending.take().is_none() {
            next.ready = next.previous.take();
        }
        self.persist(next)
    }

    pub(super) fn cancel(&mut self) -> Result<(), String> {
        if self.state.pending.is_none() {
            return Ok(());
        }
        let mut next = self.state.clone();
        next.pending = None;
        self.persist(next)
    }

    pub(super) fn refresh(&mut self, installation: &Fingerprint) -> Result<(), String> {
        let mut next = self.state.clone();
        let ready = next
            .ready
            .as_mut()
            .ok_or("resident installation was not confirmed")?;
        ready.installation = installation.clone();
        next.rejected = None;
        self.persist(next)
    }

    fn persist(&mut self, next: State) -> Result<(), String> {
        let ids = next.ids();
        // Images become durable before their pointer. The node-specific
        // catalog has no installer or other node sharing these markers.
        for id in &ids {
            self.store
                .reserve_recorded(id)
                .map_err(|error| error.to_string())?;
        }
        let bytes = serde_json::to_vec(&next).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > STATE_LIMIT {
            return Err("resident selection exceeds its byte limit".into());
        }
        let target = self.store.directory().join(STATE_FILE);
        match std::fs::symlink_metadata(&target) {
            Ok(metadata) if !metadata.is_file() => {
                return Err("resident selection target is not a regular file".into());
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.to_string());
            }
            _ => {}
        }
        let mut temporary = tempfile::NamedTempFile::new_in(self.store.directory())
            .map_err(|error| error.to_string())?;
        temporary
            .write_all(&bytes)
            .map_err(|error| error.to_string())?;
        temporary
            .as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        temporary
            .persist(&target)
            .map_err(|error| error.error.to_string())?;
        self.state = next;
        // Failure here retains extra images. It cannot invalidate the pointer
        // already committed or turn a successful readiness commit into failure.
        if let Err(error) = self.release_unused(&ids) {
            eprintln!("resident image cleanup deferred: {error}");
        }
        Ok(())
    }

    fn release_unused(&self, ids: &BTreeSet<String>) -> Result<(), String> {
        for entry in std::fs::read_dir(self.store.directory()).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_prefix(".reservation-"))
            else {
                continue;
            };
            if !valid_id(id) {
                return Err("unknown resident reservation was retained".into());
            }
            if !ids.contains(id) {
                self.store
                    .release_reservation(id)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use khor_runtime::{Contract, Image, Limits, Role, Source};
    use std::{collections::BTreeMap, time::SystemTime};

    fn store(root: &Path) -> Store {
        Store::open(
            root.into(),
            Limits {
                cache_bytes: 1024 * 1024,
                free_bytes: 0,
            },
        )
        .unwrap()
    }

    fn image(store: &Store, version: &str) -> Image {
        let contract = Contract {
            terminal: 1,
            gui: "test".into(),
            node: "test".into(),
            store: 1,
            journal: 1,
            agent: 1,
        };
        store
            .publish(
                Role::Cli,
                version,
                contract,
                BTreeMap::new(),
                Source::Bytes(version.as_bytes()),
            )
            .unwrap()
    }

    fn record(image: &Image, generation: u64) -> Selected {
        Selected {
            installation: Fingerprint {
                selected: std::path::PathBuf::from("C:\\private-fixture\\khor.exe"),
                volume: 1,
                file: generation,
                modified: SystemTime::UNIX_EPOCH,
                bytes: 1,
            },
            images: ResidentImages::test_cli(image.id().unwrap()),
        }
    }

    #[test]
    fn only_the_committed_program_under_a_live_supervisor_is_confirmed() {
        let root = tempfile::tempdir().unwrap();
        let mut selection = Selection::at(store(root.path())).unwrap();
        let first = image(&selection.store, "one");
        let second = image(&selection.store, "two");
        selection
            .persist(State {
                pending: Some(record(&first, 1)),
                ..State::default()
            })
            .unwrap();
        assert!(!Selection::confirmed_in(&selection.store, first.path()).unwrap());
        selection.confirm().unwrap();
        assert!(Selection::confirmed_in(&selection.store, first.path()).unwrap());
        let mut next = selection.state.clone();
        next.pending = Some(record(&second, 2));
        selection.persist(next).unwrap();
        assert!(!Selection::confirmed_in(&selection.store, first.path()).unwrap());
        assert!(!Selection::confirmed_in(&selection.store, second.path()).unwrap());
        selection.confirm().unwrap();
        assert!(!Selection::confirmed_in(&selection.store, first.path()).unwrap());
        assert!(Selection::confirmed_in(&selection.store, second.path()).unwrap());
        let path = selection.store.directory().to_owned();
        drop(selection);
        assert!(!Selection::confirmed_in(&store(&path), second.path()).unwrap());
    }

    #[test]
    fn reopening_rejects_unconfirmed_replacement_and_keeps_ready_images() {
        let root = tempfile::tempdir().unwrap();
        let mut selection = Selection::at(store(root.path())).unwrap();
        let ready = image(&selection.store, "one");
        let ready_id = ready.id().unwrap();
        let ready_record = record(&ready, 1);
        selection
            .persist(State {
                ready: Some(ready_record),
                ..State::default()
            })
            .unwrap();
        drop(ready);
        let pending = image(&selection.store, "two");
        let pending_id = pending.id().unwrap();
        let pending_record = record(&pending, 2);
        let mut next = selection.state.clone();
        next.pending = Some(pending_record);
        selection.persist(next).unwrap();
        drop(pending);
        drop(image(&selection.store, "three"));
        drop(selection);
        let mut reopened = Selection::at(store(root.path())).unwrap();
        assert!(reopened.state.pending.is_none());
        assert_eq!(reopened.state.rejected.as_ref().unwrap().file, 2);
        reopened.persist(reopened.state.clone()).unwrap();
        drop(image(&reopened.store, "four"));
        drop(image(&reopened.store, "five"));
        reopened.store.collect().unwrap();
        assert!(reopened.store.hold(&ready_id).is_ok());
        assert!(reopened.store.hold(&pending_id).is_err());
    }

    #[test]
    fn readiness_commit_retains_exactly_current_and_previous_reservations() {
        let root = tempfile::tempdir().unwrap();
        let mut selection = Selection::at(store(root.path())).unwrap();
        let first = image(&selection.store, "one");
        let first_id = first.id().unwrap();
        selection
            .persist(State {
                pending: Some(record(&first, 1)),
                ..State::default()
            })
            .unwrap();
        selection.confirm().unwrap();
        drop(first);
        for (generation, version) in [(2, "two"), (3, "three")] {
            let candidate = image(&selection.store, version);
            let mut next = selection.state.clone();
            next.pending = Some(record(&candidate, generation));
            selection.persist(next).unwrap();
            selection.confirm().unwrap();
        }
        assert_eq!(selection.state.ready.as_ref().unwrap().installation.file, 3);
        assert_eq!(
            selection.state.previous.as_ref().unwrap().installation.file,
            2
        );
        assert!(
            !selection
                .store
                .directory()
                .join(format!(".reservation-{first_id}"))
                .exists()
        );
        selection.collect().unwrap();
        assert!(selection.store.hold(&first_id).is_err());
        assert_eq!(selection.state.ids().len(), 2);
    }

    #[test]
    fn independent_node_catalogs_do_not_release_each_others_images() {
        let root = tempfile::tempdir().unwrap();
        let mut first = Selection::at(store(&root.path().join("first"))).unwrap();
        let mut second = Selection::at(store(&root.path().join("second"))).unwrap();
        let a = image(&first.store, "one");
        let b = image(&second.store, "one");
        let id = a.id().unwrap();
        assert_eq!(id, b.id().unwrap());
        first
            .persist(State {
                ready: Some(record(&a, 1)),
                ..State::default()
            })
            .unwrap();
        second
            .persist(State {
                ready: Some(record(&b, 1)),
                ..State::default()
            })
            .unwrap();
        drop(a);
        drop(b);
        first.persist(State::default()).unwrap();
        for version in ["two", "three"] {
            drop(image(&first.store, version));
            drop(image(&second.store, version));
        }
        first.collect().unwrap();
        second.collect().unwrap();
        assert!(first.store.hold(&id).is_err());
        assert!(second.store.hold(&id).is_ok());
    }

    #[test]
    fn failed_state_replacement_keeps_previous_reservation() {
        let root = tempfile::tempdir().unwrap();
        let mut selection = Selection::at(store(root.path())).unwrap();
        let old = image(&selection.store, "one");
        let id = old.id().unwrap();
        selection
            .persist(State {
                ready: Some(record(&old, 1)),
                ..State::default()
            })
            .unwrap();
        drop(old);
        std::fs::rename(
            root.path().join(STATE_FILE),
            root.path().join("preserved-state.json"),
        )
        .unwrap();
        std::fs::create_dir(root.path().join(STATE_FILE)).unwrap();
        let candidate = image(&selection.store, "two");
        let mut next = selection.state.clone();
        next.pending = Some(record(&candidate, 2));
        assert!(selection.persist(next).is_err());
        drop(candidate);
        drop(image(&selection.store, "three"));
        drop(image(&selection.store, "four"));
        selection.collect().unwrap();
        assert!(selection.store.hold(&id).is_ok());
        assert_eq!(selection.state.ready.as_ref().unwrap().installation.file, 1);
    }

    #[test]
    fn unknown_selection_schema_is_retained_without_adoption() {
        let root = tempfile::tempdir().unwrap();
        let cache = store(root.path());
        drop(cache);
        let path = root.path().join(STATE_FILE);
        let raw = br#"{"schema":99,"ready":null,"previous":null,"pending":null,"rejected":null}"#;
        std::fs::write(&path, raw).unwrap();
        assert!(Selection::at(store(root.path())).is_err());
        assert_eq!(std::fs::read(path).unwrap(), raw);
    }

    #[test]
    fn another_supervisor_cannot_mutate_the_same_selection() {
        let root = tempfile::tempdir().unwrap();
        let mut first = Selection::at(store(root.path())).unwrap();
        let ready = image(&first.store, "one");
        first
            .persist(State {
                ready: Some(record(&ready, 1)),
                ..State::default()
            })
            .unwrap();
        let raw = std::fs::read(root.path().join(STATE_FILE)).unwrap();
        assert!(Selection::at(store(root.path())).is_err());
        assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), raw);
    }

    #[test]
    fn contended_supervisor_is_busy_until_owner_drops() {
        let root = tempfile::tempdir().unwrap();
        let mut owner = Selection::at(store(root.path())).unwrap();
        owner.persist(State::default()).unwrap();
        let raw = std::fs::read(root.path().join(STATE_FILE)).unwrap();
        assert!(Selection::try_at(store(root.path())).unwrap().is_none());
        assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), raw);
        drop(owner);
        let successor = Selection::try_at(store(root.path())).unwrap().unwrap();
        assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), raw);
        assert!(Selection::try_at(store(root.path())).unwrap().is_none());
        drop(successor);
    }

    #[test]
    fn contended_supervisor_does_not_parse_or_rewrite_saved_state() {
        let root = tempfile::tempdir().unwrap();
        let owner = Selection::at(store(root.path())).unwrap();
        let path = root.path().join(STATE_FILE);
        let raw = b"incomplete state owned by the other supervisor";
        std::fs::write(&path, raw).unwrap();
        assert!(Selection::try_at(store(root.path())).unwrap().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        drop(owner);
        assert!(Selection::try_at(store(root.path())).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
    }

    #[test]
    fn invalid_supervisor_lock_is_not_reported_as_busy() {
        let root = tempfile::tempdir().unwrap();
        let resident_store = store(root.path());
        std::fs::create_dir(root.path().join("supervisor")).unwrap();
        assert_eq!(
            Selection::try_at(resident_store).err().as_deref(),
            Some("resident supervisor lock is not a regular file")
        );
        assert!(!root.path().join(STATE_FILE).exists());
    }

    fn restore_image(store: &Store, selected: &Selected) -> Result<Image, String> {
        store
            .hold(selected.images.ids().next().unwrap())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn missing_previous_does_not_block_valid_current_or_adopt_a_missing_image() {
        let root = tempfile::tempdir().unwrap();
        let mut selection = Selection::at(store(root.path())).unwrap();
        let previous = image(&selection.store, "previous");
        let previous_id = previous.id().unwrap();
        let directory = previous.directory().to_path_buf();
        let current = image(&selection.store, "current");
        let current_id = current.id().unwrap();
        selection
            .persist(State {
                ready: Some(record(&current, 2)),
                previous: Some(record(&previous, 1)),
                ..State::default()
            })
            .unwrap();
        drop(previous);
        drop(current);
        std::fs::remove_dir_all(&directory).unwrap();
        selection.store.release_reservation(&previous_id).unwrap();
        let (active, fallback) = selection.restore_saved(restore_image).unwrap().unwrap();
        assert_eq!(active.id().unwrap(), current_id);
        assert!(fallback.is_none());
        assert!(!directory.exists());
        assert!(selection.store.hold(&previous_id).is_err());
        assert!(
            selection
                .store
                .directory()
                .join(format!(".reservation-{previous_id}"))
                .exists()
        );
        assert_eq!(
            selection
                .state
                .previous
                .as_ref()
                .unwrap()
                .images
                .ids()
                .next()
                .unwrap(),
            previous_id
        );
        drop(active);
        drop(image(&selection.store, "later-one"));
        drop(image(&selection.store, "later-two"));
        selection.collect().unwrap();
        assert!(selection.store.hold(&current_id).is_ok());
    }

    #[test]
    fn corrupt_previous_is_retained_while_verified_current_remains_available() {
        let root = tempfile::tempdir().unwrap();
        let mut selection = Selection::at(store(root.path())).unwrap();
        let previous = image(&selection.store, "previous");
        let previous_id = previous.id().unwrap();
        let program = previous.path().to_path_buf();
        let current = image(&selection.store, "current");
        let current_id = current.id().unwrap();
        selection
            .persist(State {
                ready: Some(record(&current, 2)),
                previous: Some(record(&previous, 1)),
                ..State::default()
            })
            .unwrap();
        drop(previous);
        drop(current);
        std::fs::write(&program, b"corrupt previous payload retained").unwrap();
        selection.store.release_reservation(&previous_id).unwrap();
        let (active, fallback) = selection.restore_saved(restore_image).unwrap().unwrap();
        assert_eq!(active.id().unwrap(), current_id);
        assert!(fallback.is_none());
        assert!(selection.store.hold(&previous_id).is_err());
        assert_eq!(
            selection
                .state
                .previous
                .as_ref()
                .unwrap()
                .images
                .ids()
                .next()
                .unwrap(),
            previous_id
        );
        assert!(
            selection
                .store
                .directory()
                .join(format!(".reservation-{previous_id}"))
                .exists()
        );
        selection.collect().unwrap();
        assert_eq!(
            std::fs::read(&program).unwrap(),
            b"corrupt previous payload retained"
        );
        assert_eq!(selection.store.usage_all().unwrap().unknown_items, 1);
    }
}
