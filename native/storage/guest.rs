//! Two explicit invocations of the same test binary in a disposable guest.
//! Only the first creates a profile. The second consumes its receipt once.
//! Neither invocation uses the launcher's profile or an interactive key lookup.
#![cfg(target_arch = "aarch64")]

use super::*;
use crate::{
    model::Epoch,
    picture::ImageKind,
    rules::{Spec, book::Change},
};
use std::{
    env,
    ffi::{CStr, OsStr},
    io::Read as _,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
};

const PREFIX: &str = "cliploom-media.";
const RECEIPT: &str = "media-created";
const PIXELS: [u8; 8] = [5, 30, 90, 255, 60, 160, 220, 128];

fn owned(path: &Path, directory: bool) -> fs::Metadata {
    let m = fs::symlink_metadata(path).expect("missing guest fixture");
    assert!(m.uid() == unsafe { libc::geteuid() });
    if directory {
        assert!(m.is_dir() && m.mode() & 0o777 == 0o700);
    } else {
        assert!(m.is_file() && m.nlink() == 1);
    }
    assert!(path.canonicalize().unwrap().as_os_str() == path.as_os_str());
    m
}

fn root() -> PathBuf {
    assert!(env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref() == Ok("1"));
    assert!(env::var("USER").as_deref() == Ok("labuser"));
    let home = env::var_os("HOME").expect("missing login home");
    let tmp = PathBuf::from(env::var_os("TMPDIR").expect("missing login temp directory"));
    assert!(tmp.is_absolute());
    let tmp = tmp.canonicalize().unwrap();
    // SAFETY: both system queries use caller-owned storage. Only the actual
    // login name and home directory are compared, and no account data is logged.
    unsafe {
        let uid = libc::getuid();
        assert!(uid != 0 && uid == libc::geteuid());
        let mut record = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut result = std::ptr::null_mut();
        let mut buf = [0; 16384];
        assert_eq!(
            libc::getpwuid_r(
                uid,
                record.as_mut_ptr(),
                buf.as_mut_ptr(),
                buf.len(),
                &mut result
            ),
            0
        );
        assert!(result == record.as_mut_ptr());
        let record = record.assume_init();
        assert!(!record.pw_name.is_null() && !record.pw_dir.is_null());
        assert!(CStr::from_ptr(record.pw_name).to_bytes() == b"labuser");
        assert!(CStr::from_ptr(record.pw_dir).to_bytes() == home.as_bytes());

        let mut temp = [0; libc::PATH_MAX as usize];
        let n = libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            temp.as_mut_ptr(),
            temp.len(),
        );
        assert!((2..=temp.len()).contains(&n));
        let system = Path::new(OsStr::from_bytes(CStr::from_ptr(temp.as_ptr()).to_bytes()));
        assert!(tmp == system.canonicalize().unwrap());
    }
    let root = PathBuf::from(env::var_os("CLIPLOOM_TEST_PROFILE").expect("missing test profile"));
    assert!(root.parent() == Some(tmp.as_path()));
    let name = root.file_name().and_then(OsStr::to_str).unwrap();
    assert!(name.strip_prefix(PREFIX).is_some_and(|tail| {
        tail.len() == 12 && tail.bytes().all(|b| b.is_ascii_alphanumeric())
    }));
    owned(&root, true);
    root
}

fn contents(dir: &Path, expected: &[&str]) {
    let mut count = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(expected.iter().any(|allowed| name == OsStr::new(allowed)));
        count += 1;
    }
    assert_eq!(count, expected.len());
}

fn small_file(path: &Path) -> String {
    assert!(owned(path, false).len() <= 1024);
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .unwrap();
    let mut value = String::new();
    file.take(1025).read_to_string(&mut value).unwrap();
    assert!(value.len() <= 1024);
    value
}

// Bind the two processes to this executable and this one freshly provisioned
// tree. The opaque key reference is compared without ever exporting the key.
fn stamp(root: &Path, profile: &Path) -> String {
    let identity = |m: fs::Metadata| format!("{}-{}", m.dev(), m.ino());
    let executable = identity(env::current_exe().unwrap().metadata().unwrap());
    let base = identity(owned(root, true));
    let dir = identity(owned(profile, true));
    contents(profile, &["library.lock", "library"]);
    let lock = identity(owned(&profile.join("library.lock"), false));
    let live = profile.join("library");
    let library = identity(owned(&live, true));
    contents(&live, &["history.db", "key.id"]);
    let db = identity(owned(&live.join("history.db"), false));
    let id = small_file(&live.join("key.id"));
    assert!(id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    format!("{executable}/{base}/{dir}/{lock}/{library}/{db}/{id}")
}

fn settings(recording: Recording) -> Settings {
    Settings {
        recording,
        panel_key: Some(Key::K),
        strict: false,
        excluded: vec!["synthetic.excluded".into()],
        mask: false,
        images: true,
    }
}

fn samples() -> [Payload; 2] {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&PIXELS).unwrap();
    writer.finish().unwrap();
    [
        Payload {
            text: "fixture".into(),
            html: Some("<strong>fixture</strong>".into()),
            image: None,
        },
        Payload::picture(ImageKind::Png, bytes).unwrap(),
    ]
}

fn edit(worker: &mut Worker, edit: Edit) -> Effect {
    let Response::Committed(_, effect, _, _) = worker.execute(Command::Edit(edit)).unwrap() else {
        panic!("expected a committed fixture transaction");
    };
    effect
}

#[test]
#[ignore = "requires a fresh isolated labuser profile and creates one new Keychain item"]
fn create_media_profile() {
    let root = root();
    contents(&root, &[]);
    let dir = format!(
        "probe-{:032x}",
        u128::from_le_bytes(*random::<16>().unwrap())
    );
    let path = root.join(&dir);
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    owned(&path, true);
    contents(&path, &[]);
    let mut worker = Worker::new(Some(path.clone()));
    let Response::Loaded(state, false) = worker
        .execute(Command::Enable(settings(Recording::On)))
        .unwrap()
    else {
        panic!("fresh profile did not open");
    };
    assert!(state.history.is_empty() && state.rules.entries.is_empty());
    let epoch = Epoch::default();
    for (i, data) in samples().into_iter().enumerate() {
        let id = i as u64 + 1;
        let capture = Edit::Capture {
            stamp: crate::model::RecordStamp::new(id),
            data,
            generation: id,
            origin: Origin::Verified("synthetic.editor".into()),
            protected: false,
            applied: vec![],
            save: Default::default(),
            lease: epoch.lease(),
        };
        assert_eq!(
            edit(&mut worker, capture),
            Effect::Captured {
                generation: id,
                id,
                plain_text: false
            }
        );
    }
    let mut rules = Book::default();
    for change in [
        Change::Draft {
            id: None,
            spec: Spec::default(),
        },
        Change::Publish(1),
    ] {
        let base = rules.revision;
        rules.apply(base, change).unwrap();
        let change = Edit::Rules {
            base,
            next: Arc::new(rules.clone()),
            lease: epoch.lease(),
            review: None,
        };
        assert_eq!(edit(&mut worker, change), Effect::Rules);
    }
    assert_eq!(
        edit(
            &mut worker,
            Edit::Configure(settings(Recording::Paused), false)
        ),
        Effect::Control
    );
    worker.finish().unwrap();
    drop(worker);

    let mut receipt = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(root.join(RECEIPT))
        .unwrap();
    write!(
        receipt,
        "{dir}\n{}\n{}",
        std::process::id(),
        stamp(&root, &path)
    )
    .unwrap();
    receipt.sync_all().unwrap();
    println!("PASS guest media create records=2 png=1 html=1 rules=1");
}

#[test]
#[ignore = "requires the unconsumed result of create_media_profile in the same isolated labuser session"]
fn reopen_media_profile() {
    let root = root();
    let receipt = small_file(&root.join(RECEIPT));
    let mut parts = receipt.splitn(3, '\n');
    let dir = parts.next().unwrap();
    assert!(
        dir.strip_prefix("probe-").is_some_and(|tail| {
            tail.len() == 32 && tail.bytes().all(|b| b.is_ascii_hexdigit())
        })
    );
    let creator = parts.next().unwrap().parse::<u32>().unwrap();
    assert!(creator != std::process::id());
    contents(&root, &[dir, RECEIPT]);
    let path = root.join(dir);
    assert!(parts.next().unwrap() == stamp(&root, &path));
    // Refuse reuse before any Keychain query, even if a previous reopen failed.
    File::create_new(root.join("media-consumed")).unwrap();

    let mut worker = Worker::new(Some(path));
    let Response::Loaded(state, interrupted) = worker.execute(Command::Discover).unwrap() else {
        panic!("expected the isolated media profile");
    };
    assert!(!interrupted && state.settings == settings(Recording::Paused));
    assert!(state.history.is_persistent() && state.history.newest() == 2);
    let rows = state.history.snapshot();
    assert_eq!(rows.len(), 2);
    for (i, expected) in samples().into_iter().enumerate() {
        let row = &rows[1 - i];
        assert!(row.id == i as u64 + 1 && row.inline().is_none());
        let Response::Read(Ok(ReadResult::Detail(complete))) = worker
            .execute(Command::Read(Read::Detail(row.clone()), Arc::new(|| true)))
            .unwrap()
        else {
            panic!("missing guest detail");
        };
        assert!(complete.id == row.id && complete.inline().unwrap().as_ref() == &expected);
        assert!(row.origin == Origin::Verified("synthetic.editor".into()));
    }
    let Response::Read(Ok(ReadResult::Thumbnail(pic))) = worker
        .execute(Command::Read(
            Read::Thumbnail(rows[0].clone()),
            Arc::new(|| true),
        ))
        .unwrap()
    else {
        panic!("missing guest thumbnail");
    };
    let raster = pic.render(320).unwrap();
    assert!((raster.width, raster.height) == (2, 1) && *raster.rgba == PIXELS);
    assert_eq!(state.rules.entries.len(), 1);
    let rule = &state.rules.entries[0];
    assert!(state.rules.revision == 2 && rule.enabled && rule.active == Some(1));
    let mut expected = Spec::default();
    expected.steps[0].id = 1;
    assert!(rule.draft.is_none() && rule.published() == Some(&expected));
    worker.finish().unwrap();
    println!(
        "PASS guest media reopen records=2 png=1 html=1 rules=1 paused=true interrupted=false"
    );
}
