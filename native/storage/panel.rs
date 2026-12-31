//! The launch preference is deliberately not Settings: it contains only the
//! panel binding. Active libraries always use their own committed profile.
use super::{Error, Key, Response, Worker, private_directory, random};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::Path,
};

const NAME: &str = "panel-shortcut";
const PREFIX: &str = "P1:";
const MAX_BYTES: u64 = 7;

impl Worker {
    pub(super) fn inactive(&self, fallback: Option<Key>) -> Response {
        let preference = match self.directory.as_deref() {
            Some(dir) => read(dir),
            None => Ok(self.fixture_panel),
        };
        Response::Inactive {
            unreadable: preference.is_err(),
            panel_key: preference.ok().flatten().unwrap_or(fallback),
        }
    }

    pub(super) fn save_panel(&mut self, key: Option<Key>) -> bool {
        if self.database.is_some() || self.last_error.is_some() || self.suspended {
            return false;
        }
        if let Some(dir) = self.directory.as_deref() {
            write(dir, key).is_ok()
        } else {
            self.fixture_panel = Some(key);
            true
        }
    }
}

// Missing and deliberately disabled have different meanings.
fn read(dir: &Path) -> Result<Option<Option<Key>>, Error> {
    let regular = |path: &Path, folder| match fs::symlink_metadata(path) {
        Ok(meta) if folder && meta.is_dir() => Ok(true),
        Ok(meta) if !folder && meta.is_file() && meta.len() <= MAX_BYTES => Ok(true),
        Ok(_) => Err(Error::Invalid),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    };
    let file = dir.join(NAME);
    if !regular(dir, true)? || !regular(&file, false)? {
        return Ok(None);
    }
    let mut data = String::new();
    File::open(file)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut data)?;
    let raw = data.strip_prefix(PREFIX).ok_or(Error::Invalid)?;
    match raw {
        "-" => Ok(Some(None)),
        _ => Key::decode(raw)
            .map(|key| Some(Some(key)))
            .ok_or(Error::Invalid),
    }
}

fn write(dir: &Path, key: Option<Key>) -> Result<(), Error> {
    private_directory(dir)?;
    let file = dir.join(NAME);
    match fs::symlink_metadata(&file) {
        Ok(meta) if !meta.is_file() => return Err(Error::Invalid),
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
        _ => (),
    }
    let nonce = u64::from_le_bytes(*random::<8>()?);
    let temp = dir.join(format!(".{NAME}-{nonce:016x}"));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut pending = options.open(&temp)?;
    let result = (|| {
        write!(
            pending,
            "{PREFIX}{}",
            key.map(Key::encode).unwrap_or_else(|| "-".into())
        )?;
        pending.sync_all()?;
        drop(pending);
        fs::rename(&temp, file)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{Command, Database, Edit, Recording, Settings};
    use std::path::PathBuf;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let nonce = u64::from_le_bytes(*random::<8>().unwrap());
            let root = std::env::temp_dir().join(format!("cliploom-panel-{nonce:016x}"));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        fn worker(&self) -> Worker {
            Worker::new(Some(self.0.join("M1")))
        }
        fn file(&self) -> PathBuf {
            self.0.join("M1").join(NAME)
        }
        fn discover(&self) -> (Option<Key>, bool) {
            match self.worker().execute(Command::Discover).unwrap() {
                Response::Inactive {
                    panel_key,
                    unreadable,
                } => (panel_key, unreadable),
                _ => panic!("a startup preference must not open a database"),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn launch_preference_survives_new_workers_without_provisioning_any_library() {
        let area = Fixture::new();
        assert_eq!(area.discover(), (Some(Key::DEFAULT_PANEL), false));
        assert!(!area.0.join("M1").exists());
        let key = Key::new(Key::CTRL | Key::SHIFT, '/').unwrap();
        for (choice, data) in [
            (Some(key), "P1:5:2F"),
            (Some(Key::V), "P1:V"),
            (None, "P1:-"),
        ] {
            assert!(matches!(
                area.worker().execute(Command::SavePanel(choice)).unwrap(),
                Response::PanelSaved(true)
            ));
            assert_eq!(area.discover(), (choice, false));
            assert_eq!(fs::read_dir(area.0.join("M1")).unwrap().count(), 1);
            assert_eq!(fs::read(area.file()).unwrap(), data.as_bytes());
        }
    }

    #[test]
    fn a_broken_shortcut_never_becomes_library_failure_or_a_paste_shortcut() {
        let area = Fixture::new();
        private_directory(&area.0.join("M1")).unwrap();
        for invalid in ["", "P1:", "P2:K", "P1:1:56", "P1:2:56\n"] {
            fs::write(area.file(), invalid).unwrap();
            assert_eq!(area.discover(), (Some(Key::DEFAULT_PANEL), true));
        }
        fs::remove_file(area.file()).unwrap();
        fs::create_dir(area.file()).unwrap();
        let mut worker = area.worker();
        assert!(matches!(
            worker.execute(Command::SavePanel(None)),
            Ok(Response::PanelSaved(false))
        ));
        assert!(area.file().is_dir());
        assert!(worker.last_error.is_none() && worker.database.is_none());
    }

    #[test]
    fn a_live_profile_is_authoritative_even_if_an_old_launch_file_disagrees() {
        let area = Fixture::new();
        let mut worker = area.worker();
        assert!(worker.save_panel(Some(Key::B)));
        let settings = Settings {
            recording: Recording::Paused,
            panel_key: Some(Key::K),
            strict: true,
            excluded: vec!["private fixture".into()],
            mask: true,
            images: false,
        };
        worker.database = Some(
            Database::create(None, &random::<32>().unwrap(), "fixture", settings.clone()).unwrap(),
        );
        assert!(!worker.save_panel(None));
        let Response::Loaded(opened, _) = worker.execute(Command::Discover).unwrap() else {
            panic!("active library must take precedence");
        };
        assert!(opened.settings == settings);
        let key = Key::new(Key::ALT, '.').unwrap();
        worker
            .execute(Command::Edit(Edit::Shortcut(Some(key))))
            .unwrap();
        assert_eq!(
            worker.database.as_ref().unwrap().state().settings.panel_key,
            Some(key)
        );
        assert_eq!(fs::read(area.file()).unwrap(), b"P1:B");
    }
}
