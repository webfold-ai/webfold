use image::{ImageBuffer, Rgba, RgbaImage};
use webfold_qa::visual::{BaselineError, BaselineKey, BaselineStore, ProposeOutcome};

fn img(c: u8) -> RgbaImage {
    ImageBuffer::from_pixel(8, 6, Rgba([c, c, c, 255]))
}

fn key() -> BaselineKey {
    BaselineKey::new("button/primary", 1280, 720, "light", "en-US")
}

#[test]
fn propose_accept_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    assert!(store.baseline("main", &key()).unwrap().is_none());

    assert_eq!(
        store.propose("main", &key(), &img(10), None).unwrap(),
        ProposeOutcome::New
    );
    let pending = store.list_pending("main").unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].key, key());
    assert!(pending[0].replaces.is_none());
    // Not a baseline until accepted.
    assert!(store.baseline("main", &key()).unwrap().is_none());

    let stored = store.accept("main", &key()).unwrap();
    assert_eq!((stored.width, stored.height), (8, 6));
    assert!(store.list_pending("main").unwrap().is_empty());
    let got = store.baseline("main", &key()).unwrap().unwrap();
    assert_eq!(got.blake3, stored.blake3);
    // The image comes back pixel-identical.
    assert_eq!(store.load_image(&got.blake3).unwrap(), img(10));

    // Same pixels again: unchanged, nothing pending.
    assert_eq!(
        store.propose("main", &key(), &img(10), None).unwrap(),
        ProposeOutcome::Unchanged
    );
    assert!(store.list_pending("main").unwrap().is_empty());
}

#[test]
fn changed_image_is_pending_and_reject_keeps_the_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    store.propose("main", &key(), &img(10), None).unwrap();
    let first = store.accept("main", &key()).unwrap();

    assert_eq!(
        store.propose("main", &key(), &img(200), None).unwrap(),
        ProposeOutcome::Changed
    );
    let pending = store.list_pending("main").unwrap();
    assert_eq!(pending[0].replaces.as_deref(), Some(first.blake3.as_str()));

    store.reject("main", &key()).unwrap();
    assert!(store.list_pending("main").unwrap().is_empty());
    assert_eq!(
        store.baseline("main", &key()).unwrap().unwrap().blake3,
        first.blake3
    );

    // Propose and accept the change: baseline moves.
    store.propose("main", &key(), &img(200), None).unwrap();
    let second = store.accept("main", &key()).unwrap();
    assert_ne!(second.blake3, first.blake3);
}

#[test]
fn accept_and_reject_without_pending_are_typed_errors() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    assert!(matches!(
        store.accept("main", &key()),
        Err(BaselineError::NotPending(..))
    ));
    assert!(matches!(
        store.reject("main", &key()),
        Err(BaselineError::NotPending(..))
    ));
}

#[test]
fn unchanged_proposal_clears_a_stale_pending_entry() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    store.propose("main", &key(), &img(10), None).unwrap();
    store.accept("main", &key()).unwrap();
    store.propose("main", &key(), &img(99), None).unwrap();
    assert_eq!(store.list_pending("main").unwrap().len(), 1);
    // The page went back to the baseline rendering.
    assert_eq!(
        store.propose("main", &key(), &img(10), None).unwrap(),
        ProposeOutcome::Unchanged
    );
    assert!(store.list_pending("main").unwrap().is_empty());
}

#[test]
fn baselines_are_keyed_by_viewport_theme_and_locale() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    let variants = [
        key(),
        BaselineKey::new("button/primary", 375, 667, "light", "en-US"),
        BaselineKey::new("button/primary", 1280, 720, "dark", "en-US"),
        BaselineKey::new("button/primary", 1280, 720, "light", "de-DE"),
        BaselineKey::new("button/secondary", 1280, 720, "light", "en-US"),
    ];
    let ids: std::collections::HashSet<_> = variants.iter().map(|k| k.id()).collect();
    assert_eq!(
        ids.len(),
        variants.len(),
        "every axis must change the key id"
    );
    for (i, k) in variants.iter().enumerate() {
        store.propose("main", k, &img(i as u8 * 40), None).unwrap();
        store.accept("main", k).unwrap();
    }
    assert_eq!(store.list_baselines("main").unwrap().len(), variants.len());
    for (i, k) in variants.iter().enumerate() {
        let b = store.baseline("main", k).unwrap().unwrap();
        assert_eq!(store.load_image(&b.blake3).unwrap(), img(i as u8 * 40));
    }
}

#[test]
fn branches_are_isolated_and_fall_back_to_the_default_branch() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    store.propose("main", &key(), &img(10), None).unwrap();
    store.accept("main", &key()).unwrap();

    assert!(store.baseline("feature/x", &key()).unwrap().is_none());
    let (b, from) = store.resolve("feature/x", "main", &key()).unwrap().unwrap();
    assert_eq!(from, "main");

    // The feature branch changes the screenshot; propose against the inherited baseline.
    assert_eq!(
        store
            .propose("feature/x", &key(), &img(10), Some(&b))
            .unwrap(),
        ProposeOutcome::Unchanged
    );
    assert_eq!(
        store
            .propose("feature/x", &key(), &img(77), Some(&b))
            .unwrap(),
        ProposeOutcome::Changed
    );
    store.accept("feature/x", &key()).unwrap();
    let (fb, from) = store.resolve("feature/x", "main", &key()).unwrap().unwrap();
    assert_eq!(from, "feature/x");
    assert_ne!(fb.blake3, b.blake3);
    // main is untouched.
    assert_eq!(
        store.baseline("main", &key()).unwrap().unwrap().blake3,
        b.blake3
    );
    // Pending lists are per-branch.
    store.propose("feature/y", &key(), &img(1), None).unwrap();
    assert!(store.list_pending("main").unwrap().is_empty());
    assert_eq!(store.list_pending("feature/y").unwrap().len(), 1);
}

#[test]
fn hostile_branch_names_cannot_escape_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("store");
    let store = BaselineStore::open(&root);
    for branch in ["../../evil", "/abs/path", "a/../../b", ".."] {
        store.propose(branch, &key(), &img(3), None).unwrap();
        store.accept(branch, &key()).unwrap();
    }
    // Nothing was written outside the root.
    let outside: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(outside, vec![std::ffi::OsString::from("store")]);
    // Distinct hostile names stay distinct.
    assert_eq!(std::fs::read_dir(root.join("branches")).unwrap().count(), 4);
    assert!(matches!(
        store.baseline("", &key()),
        Err(BaselineError::InvalidBranch(_))
    ));
}

#[test]
fn invalid_keys_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    for bad in [
        BaselineKey::new("", 10, 10, "light", "en"),
        BaselineKey::new("x", 0, 10, "light", "en"),
        BaselineKey::new("x", 10, 10, "li\0ght", "en"),
    ] {
        assert!(matches!(
            store.propose("main", &bad, &img(1), None),
            Err(BaselineError::InvalidKey(_))
        ));
    }
}

#[test]
fn identical_images_share_one_object_and_corruption_is_detected() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    let h1 = store.put_image(&img(5)).unwrap();
    let h2 = store.put_image(&img(5)).unwrap();
    assert_eq!(h1, h2);
    let objs: Vec<_> = walk(&dir.path().join("objects"));
    assert_eq!(objs.len(), 1, "content addressing dedups: {objs:?}");

    // Flip a byte in the stored object: load must refuse it.
    let path = &objs[0];
    let mut bytes = std::fs::read(path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(path, bytes).unwrap();
    assert!(matches!(
        store.load_image(&h1),
        Err(BaselineError::Corrupt { .. })
    ));
    assert!(matches!(
        store.load_image("deadbeefdeadbeef"),
        Err(BaselineError::MissingObject(_))
    ));
    assert!(matches!(
        store.load_image("../../x"),
        Err(BaselineError::MissingObject(_))
    ));
}

#[test]
fn accept_refuses_to_point_at_a_missing_object() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    store.propose("main", &key(), &img(5), None).unwrap();
    for f in walk(&dir.path().join("objects")) {
        std::fs::remove_file(f).unwrap();
    }
    assert!(matches!(
        store.accept("main", &key()),
        Err(BaselineError::MissingObject(_))
    ));
    assert!(
        store.baseline("main", &key()).unwrap().is_none(),
        "manifest unchanged"
    );
    assert_eq!(
        store.list_pending("main").unwrap().len(),
        1,
        "still pending"
    );
}

#[test]
fn gc_removes_only_unreferenced_objects_and_no_temp_files_remain() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    store.propose("main", &key(), &img(1), None).unwrap();
    store.accept("main", &key()).unwrap();
    store.propose("main", &key(), &img(2), None).unwrap();
    store.reject("main", &key()).unwrap(); // img(2) now unreferenced
    store.put_image(&img(3)).unwrap(); // orphan
    assert_eq!(store.gc().unwrap(), 2);
    let b = store.baseline("main", &key()).unwrap().unwrap();
    assert_eq!(store.load_image(&b.blake3).unwrap(), img(1));
    let tmp: Vec<_> = walk(dir.path())
        .into_iter()
        .filter(|p| p.to_string_lossy().contains(".tmp."))
        .collect();
    assert!(tmp.is_empty(), "{tmp:?}");
}

#[test]
fn accept_all_promotes_everything_pending() {
    let dir = tempfile::tempdir().unwrap();
    let store = BaselineStore::open(dir.path());
    for i in 0..3u32 {
        let k = BaselineKey::new(&format!("s{i}"), 100, 100, "light", "en");
        store.propose("main", &k, &img(i as u8), None).unwrap();
    }
    assert_eq!(store.accept_all("main").unwrap(), 3);
    assert_eq!(store.list_baselines("main").unwrap().len(), 3);
    assert!(store.list_pending("main").unwrap().is_empty());
    assert_eq!(store.accept_all("main").unwrap(), 0);
}

fn walk(p: &std::path::Path) -> Vec<std::path::PathBuf> {
    walkdir::WalkDir::new(p)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .collect()
}
