use std::{fs, io::Write, path::Path, process::Command};

use origin_index::{index, list, status};
use serde_json::Value;
use tempfile::tempdir;

// A valid, short mono PCM clip with a controllable sample byte.
fn sound(path: &Path, sample: u8) {
    let mut file = fs::File::create(path).unwrap();
    file.write_all(b"RIFF\x34\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x10\0\0\0").unwrap();
    file.write_all(&[sample; 16]).unwrap();
}
fn assets(db: &Path, duplicates: bool) -> Vec<Value> {
    let mut rows = Vec::new();
    list(db, duplicates, |v| {
        rows.push(v);
        Ok(())
    })
    .unwrap();
    rows
}
fn root_status(db: &Path) -> Value {
    let mut row = Value::Null;
    status(db, |v| {
        row = v;
        Ok(())
    })
    .unwrap();
    row
}

#[test]
fn incremental_duplicate_missing_and_restored() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("index.db");
    let root = temp.path().join("gốc");
    fs::create_dir_all(root.join("nested")).unwrap();
    let a = root.join("mưa.wav");
    let b = root.join("nested/copy.WAV");
    sound(&a, 128);
    fs::copy(&a, &b).unwrap();
    fs::write(root.join("excluded.txt"), "ignore").unwrap();
    let first = index(&root, &db, 2, false, |_| {}).unwrap();
    assert_eq!((first.indexed, first.bytes_hashed), (2, 120));
    let rows = assets(&db, true);
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["asset_id"], rows[1]["asset_id"]);
    assert_eq!(rows[0]["sha256"], rows[1]["sha256"]);
    assert_eq!(rows[0]["metadata"]["kind"], "audio");
    let next = index(&root, &db, 1, false, |_| {}).unwrap();
    assert_eq!((next.skipped, next.indexed, next.bytes_hashed), (2, 0, 0));
    fs::rename(&b, root.join("removed.tmp")).unwrap();
    let removed = index(&root, &db, 1, false, |_| {}).unwrap();
    assert_eq!(removed.missing, 1);
    assert_eq!(root_status(&db)["missing"], 1);
    assert!(assets(&db, true).is_empty());
    fs::rename(root.join("removed.tmp"), &b).unwrap();
    let restored = index(&root, &db, 1, false, |_| {}).unwrap();
    assert_eq!((restored.skipped, restored.indexed), (1, 1));
    assert_eq!(rows, assets(&db, true));
    let original = fs::metadata(&a).unwrap().modified().unwrap();
    sound(&a, 145);
    fs::File::options()
        .write(true)
        .open(&a)
        .unwrap()
        .set_modified(original)
        .unwrap();
    let verified = index(&root, &db, 2, true, |_| {}).unwrap();
    assert_eq!(verified.indexed, 2);
    assert!(assets(&db, true).is_empty());
    fs::OpenOptions::new()
        .append(true)
        .open(&a)
        .unwrap()
        .write_all(&[0; 8])
        .unwrap();
    let changed = index(&root, &db, 2, false, |_| {}).unwrap();
    assert_eq!((changed.skipped, changed.indexed), (1, 1));
}

#[test]
fn disconnect_and_wrong_drive_preserve_catalog() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("index.db");
    let root = temp.path().join("drive");
    let detached = temp.path().join("disconnected");
    fs::create_dir(&root).unwrap();
    sound(&root.join("file.wav"), 128);
    index(&root, &db, 1, false, |_| {}).unwrap();
    let initial = assets(&db, false);
    fs::rename(&root, &detached).unwrap();
    assert_eq!(root_status(&db)["availability"], "offline");
    assert!(index(&root, &db, 1, false, |_| {}).is_err());
    fs::create_dir(&root).unwrap();
    assert_eq!(root_status(&db)["availability"], "different_root");
    assert!(index(&root, &db, 1, false, |_| {}).is_err());
    assert_eq!(initial, assets(&db, false));
    fs::rename(&root, temp.path().join("other-drive")).unwrap();
    fs::rename(&detached, &root).unwrap();
    assert_eq!(index(&root, &db, 1, false, |_| {}).unwrap().skipped, 1);
    assert_eq!(root_status(&db)["availability"], "online");
}

#[test]
fn checkpoint_survives_process_exit() {
    const CHILD: &str = "ORIGIN_TEST_EXIT_AFTER_FIRST";
    if let Some(dir) = std::env::var_os(CHILD) {
        let root = Path::new(&dir);
        index(root, &root.join("catalog.db"), 1, false, |p| {
            if p.indexed == 1 {
                std::process::exit(42);
            }
        })
        .unwrap();
        panic!("checkpoint was never reached");
    }
    let temp = tempdir().unwrap();
    let root = temp.path();
    let db = root.join("catalog.db");
    sound(&root.join("a.wav"), 128);
    sound(&root.join("b.wav"), 129);
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "checkpoint_survives_process_exit"])
        .env(CHILD, root)
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(42),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
    assert_eq!(root_status(&db)["pending"], 1);
    let result = index(root, &db, 1, false, |_| {}).unwrap();
    assert_eq!((result.indexed, result.skipped), (1, 1));
    assert_eq!(root_status(&db)["ready"], 2);
}

#[test]
fn isolate_bad_files_retry_and_reject_concurrent_writers() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let db = root.join("library.sqlite");
    let broken = root.join("bad.wav");
    fs::write(&broken, b"broken").unwrap();
    sound(&root.join("a.wav"), 128);
    let first = index(root, &db, 1, false, |_| {
        assert!(index(root, &db, 1, false, |_| {}).is_err());
    })
    .unwrap();
    assert_eq!((first.failed, first.indexed), (1, 1));
    assert!(
        assets(&db, false)
            .iter()
            .any(|r| r["state"] == "failed" && r["error"].is_string())
    );
    sound(&broken, 129);
    let retry = index(root, &db, 1, false, |_| {}).unwrap();
    assert_eq!((retry.skipped, retry.indexed, retry.failed), (1, 1, 0));
    assert_eq!(root_status(&db)["failed"], 0);
}

#[test]
fn protect_inputs_and_unrelated_databases() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let file = root.join("clip.wav");
    sound(&file, 128);
    let before = fs::read(&file).unwrap();
    assert!(index(root, &file, 1, false, |_| {}).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
    let db = root.join("other.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("CREATE TABLE unrelated (id INTEGER)")
        .unwrap();
    let before = fs::read(&db).unwrap();
    assert!(index(root, &db, 1, false, |_| {}).is_err());
    assert_eq!(fs::read(&db).unwrap(), before);
}

#[test]
fn disjoint_roots_share_duplicates_without_counting_nested_paths_twice() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("multi.db");
    let a = temp.path().join("one");
    let b = temp.path().join("two");
    fs::create_dir_all(a.join("nested")).unwrap();
    fs::create_dir(&b).unwrap();
    sound(&a.join("nested/track.wav"), 128);
    sound(&b.join("other.wav"), 128);
    index(&a, &db, 2, false, |_| {}).unwrap();
    assert!(index(&a.join("nested"), &db, 1, false, |_| {}).is_err());
    assert!(index(temp.path(), &db, 1, false, |_| {}).is_err());
    index(&b, &db, 2, false, |_| {}).unwrap();
    let rows = assets(&db, true);
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["root_id"], rows[1]["root_id"]);
}

#[test]
fn upgrades_v1_without_reindexing_assets() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("existing.db");
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute_batch(include_str!("../src/schema.sql"))
        .unwrap();
    connection
        .execute(
            "INSERT INTO roots(id,path,identity) VALUES(41,'old','offline')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO assets(id,root_id,relative_path,bytes,modified_ns,state,sha256,metadata)
        VALUES(77,41,'example.mp4',1024,'1','ready','test','{}')",
            [],
        )
        .unwrap();
    drop(connection);
    let before = assets(&db, false);
    index(temp.path(), &db, 1, false, |_| {}).unwrap();
    assert_eq!(before, assets(&db, false));
    assert_eq!(before[0]["asset_id"], 77);
    origin_index::sampling::list(&db, None, |_| panic!("unexpected sample")).unwrap();
}
