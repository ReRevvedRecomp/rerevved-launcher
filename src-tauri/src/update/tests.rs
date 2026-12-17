use super::swap::Fuse;
use super::testkit::{self, build, install, release, snapshot, Fake, FakeHttp};
use super::*;
use crate::folder::GameFolder;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

const STOPPED: GameState = GameState::Stopped;
const GAME_FILE: &str = if cfg!(windows) { "rerevved.exe" } else { "rerevved" };
const LAUNCHER_FILE: &str = super::LAUNCHER_EXE;

struct Env {
    dir: tempfile::TempDir,
    folder: GameFolder,
    http: FakeHttp,
    v1: Fake,
    v2: Fake,
    game: Rc<Cell<GameState>>,
    game_fn: Box<dyn Fn() -> GameState>,
}

impl Env {
    fn updater(&self) -> Updater<'_> {
        Updater {
            folder: &self.folder,
            http: &self.http,
            progress: &|_| {},
            game: &*self.game_fn,
        }
    }

    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.dir.path().join(rel)
    }

    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        snapshot(self.dir.path())
    }
}

fn v1_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (GAME_FILE, "exe1"),
        (LAUNCHER_FILE, "launcher1"),
        ("mods/a.lua", "a1"),
        ("mods/old.lua", "old1"),
        ("data/keep.bin", "keep"),
    ]
}

fn v2_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (GAME_FILE, "exe2"),
        (LAUNCHER_FILE, "launcher2"),
        ("mods/a.lua", "a1"),
        ("mods/new.lua", "new2"),
        ("data/keep.bin", "keep"),
    ]
}

fn env_with(v2: Fake) -> Env {
    env_with_versions(release("1.0.0", &v1_files()), v2)
}

fn env_with_versions(v1: Fake, v2: Fake) -> Env {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), &v1);
    for (path, body) in [
        ("userdata/launcher.toml", "profile = 'x'"),
        ("userdata/saves/slot1.sav", "save"),
        ("game/iso/default.xex", "retail"),
        ("mods/player.lua", "mine"),
    ] {
        let target = dir.path().join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, body).unwrap();
    }
    let http = FakeHttp::default();
    http.serve(&v1);
    http.serve(&v2);
    let game = Rc::new(Cell::new(STOPPED));
    let seen = game.clone();
    Env {
        folder: GameFolder::new(dir.path()),
        dir,
        http,
        v1,
        v2,
        game,
        game_fn: Box::new(move || seen.get()),
    }
}

fn env() -> Env {
    env_with(release("2.0.0", &v2_files()))
}

fn expected(env: &Env, fake: &Fake) -> BTreeMap<String, Vec<u8>> {
    let mut map: BTreeMap<String, Vec<u8>> = env
        .files()
        .into_iter()
        .filter(|(k, _)| {
            k.starts_with("userdata/") || k.starts_with("game/") || k == "mods/player.lua"
        })
        .collect();
    for (path, bytes) in &fake.files {
        map.insert(path.clone(), bytes.clone());
    }
    map.insert("rerevved-release.json".into(), fake.inner.clone());
    map
}

fn old_set(env: &Env) -> BTreeMap<String, Vec<u8>> {
    expected(env, &env.v1)
}

fn new_set(env: &Env) -> BTreeMap<String, Vec<u8>> {
    expected(env, &env.v2)
}

fn leftovers_gone(env: &Env) {
    assert!(!env.path(".update/journal.json").exists());
    assert!(!env.path(".update/staged").exists());
    assert!(env.path(".update/trash").read_dir().map_or(true, |mut d| d.next().is_none()));
    let parts = std::fs::read_dir(env.path(".update"))
        .map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".part")).count())
        .unwrap_or(0);
    assert_eq!(parts, 0);
}

#[cfg(windows)]
fn lock(path: &std::path::Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    // Share read and write but not delete, so the file cannot be renamed.
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(path)
        .unwrap()
}

#[test]
fn check_offers_a_newer_stable_release_and_keeps_the_last_good_copy() {
    let env = env();
    let info = env.updater().check();
    assert_eq!(info.installed.as_deref(), Some("1.0.0"));
    assert_eq!(info.available.as_deref(), Some("2.0.0"));
    assert_eq!(
        info.notes_url.as_deref(),
        Some("https://github.com/ReRevvedRecomp/rerevved/releases/tag/v2.0.0")
    );
    assert_eq!(info.notes.as_deref(), Some("- Changes in 2.0.0"));
    assert_eq!(info.note, None);

    // Unchanged on the server: the ETag answers and the cached copy is used.
    let again = env.updater().check();
    assert_eq!(again.available.as_deref(), Some("2.0.0"));
    assert_eq!(again.notes, info.notes);
    assert_eq!(again.note, None);

    env.http.go_offline();
    let offline = env.updater().check();
    assert_eq!(offline.available.as_deref(), Some("2.0.0"));
    assert!(offline.note.unwrap().contains("Could not check for updates"));
}

#[test]
fn check_without_a_cache_reports_the_failure_only() {
    let env = env();
    env.http.go_offline();
    let info = env.updater().check();
    assert_eq!(info.latest, None);
    assert_eq!(info.available, None);
    assert!(info.note.unwrap().contains("Could not check for updates"));
}

#[test]
fn a_bad_manifest_from_the_server_falls_back_to_the_cache() {
    let env = env();
    env.updater().check();
    env.http.serve_latest_text(&env.v2.asset.replace(r#""schema":1"#, r#""schema":9"#));
    let info = env.updater().check();
    assert_eq!(info.available.as_deref(), Some("2.0.0"));
    assert!(info.note.unwrap().contains("unsupported schema"));
}

#[test]
fn only_a_newer_stable_version_is_offered() {
    for latest in ["1.0.0", "0.9.0", "2.0.0-rc.1"] {
        let env = env_with(release(latest, &v2_files()));
        let info = env.updater().check();
        assert_eq!(info.latest.as_deref(), Some(latest));
        assert_eq!(info.available, None, "{latest}");
    }
    let env = env_with(release("1.10.0", &v2_files()));
    assert_eq!(env.updater().check().available.as_deref(), Some("1.10.0"));
}

#[test]
fn a_folder_without_a_manifest_cannot_be_updated() {
    let env = env();
    std::fs::remove_file(env.path("rerevved-release.json")).unwrap();
    let info = env.updater().check();
    assert!(info.cannot_update.unwrap().contains("by hand"));
    assert_eq!(info.available, None);
    assert_eq!(env.http.get_count(), 0);
    assert!(env.updater().apply().is_err());
    assert!(env.updater().verify().is_err());
}

#[test]
fn apply_replaces_adds_and_retires_files_and_keeps_the_rest() {
    let env = env();
    env.updater().apply().unwrap();
    assert_eq!(env.files(), new_set(&env));
    leftovers_gone(&env);
    assert_eq!(env.updater().status().installed.as_deref(), Some("2.0.0"));
    assert_eq!(env.updater().status().previous.as_deref(), Some("1.0.0"));
    let saved = env.path(".update/previous/1.0.0");
    assert_eq!(std::fs::read(saved.join(GAME_FILE)).unwrap(), b"exe1");
    assert_eq!(std::fs::read(saved.join("mods/old.lua")).unwrap(), b"old1");
    assert_eq!(std::fs::read(saved.join("rerevved-release.json")).unwrap(), env.v1.inner);
    assert!(!saved.join("mods/a.lua").exists());
}

#[test]
fn the_launcher_exe_is_renamed_aside_and_a_restart_is_offered() {
    let env = env();
    let outcome = env.updater().apply().unwrap();
    assert!(outcome.restart);
    assert_eq!(outcome.version, "2.0.0");
    assert_eq!(std::fs::read(env.path(LAUNCHER_FILE)).unwrap(), b"launcher2");
    assert_eq!(
        std::fs::read(env.path(&format!(".update/previous/1.0.0/{LAUNCHER_FILE}"))).unwrap(),
        b"launcher1"
    );
}

#[cfg(unix)]
#[test]
fn a_unix_archive_restores_executable_bits() {
    use std::os::unix::fs::PermissionsExt;

    let env = env();
    for name in [GAME_FILE, LAUNCHER_FILE] {
        std::fs::set_permissions(env.path(name), std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let report = env.updater().verify().unwrap();
    assert!(report.changed.contains(&GAME_FILE.to_string()));
    assert!(report.changed.contains(&LAUNCHER_FILE.to_string()));
    env.updater().apply().unwrap();
    for name in [GAME_FILE, LAUNCHER_FILE] {
        assert_ne!(
            std::fs::metadata(env.path(name)).unwrap().permissions().mode() & 0o111,
            0,
            "{name} is not executable"
        );
    }
}

#[cfg(unix)]
#[test]
fn unix_owner_execute_bit_is_required_and_restored_on_revert() {
    use std::os::unix::fs::PermissionsExt;

    let env = env();
    for name in [GAME_FILE, LAUNCHER_FILE] {
        std::fs::set_permissions(env.path(name), std::fs::Permissions::from_mode(0o655)).unwrap();
    }
    let report = env.updater().verify().unwrap();
    assert!(report.changed.contains(&GAME_FILE.to_string()));
    assert!(report.changed.contains(&LAUNCHER_FILE.to_string()));
    env.updater().apply().unwrap();
    for name in [GAME_FILE, LAUNCHER_FILE] {
        assert_ne!(
            std::fs::metadata(env.path(name)).unwrap().permissions().mode() & 0o100,
            0,
            "{name} lost the owner execute bit"
        );
    }
    env.updater().revert().unwrap();
    for name in [GAME_FILE, LAUNCHER_FILE] {
        assert_ne!(
            std::fs::metadata(env.path(name)).unwrap().permissions().mode() & 0o100,
            0,
            "{name} was restored without the owner execute bit"
        );
    }
}

#[cfg(unix)]
#[test]
fn unix_case_only_update_is_refused_without_touching_files() {
    let v1 = release(
        "1.0.0",
        &[
            (GAME_FILE, "exe1"),
            (LAUNCHER_FILE, "launcher1"),
            ("mods/A.lua", "old"),
        ],
    );
    let v2 = release(
        "2.0.0",
        &[
            (GAME_FILE, "exe2"),
            (LAUNCHER_FILE, "launcher2"),
            ("mods/a.lua", "new"),
        ],
    );
    let env = env_with_versions(v1, v2);
    std::fs::write(env.path("mods/a.lua"), "mine").unwrap();
    let before = env.files();
    let err = env.updater().apply().unwrap_err().to_string();
    assert!(err.contains("case"), "{err}");
    assert_eq!(env.files(), before);
}

#[cfg(unix)]
#[test]
fn unix_case_only_revert_is_refused_without_touching_files() {
    let v1 = release(
        "1.0.0",
        &[
            (GAME_FILE, "exe1"),
            (LAUNCHER_FILE, "launcher1"),
            ("mods/A.lua", "old"),
        ],
    );
    let v2 = release(
        "2.0.0",
        &[
            (GAME_FILE, "exe2"),
            (LAUNCHER_FILE, "launcher2"),
            ("mods/A.lua", "new"),
        ],
    );
    let env = env_with_versions(v1, v2);
    env.updater().apply().unwrap();
    let altered = String::from_utf8(env.v2.inner.clone())
        .unwrap()
        .replace("mods/A.lua", "mods/a.lua");
    std::fs::write(env.path("rerevved-release.json"), altered).unwrap();
    let before = env.files();
    let err = env.updater().revert().unwrap_err().to_string();
    assert!(err.contains("case"), "{err}");
    assert_eq!(env.files(), before);
}

#[test]
fn a_dropped_file_is_retired_only_while_it_matches_the_old_release() {
    let unchanged = env();
    unchanged.updater().apply().unwrap();
    assert!(!unchanged.path("mods/old.lua").exists());

    let edited = env();
    std::fs::write(edited.path("mods/old.lua"), "player edit").unwrap();
    edited.updater().apply().unwrap();
    assert_eq!(std::fs::read(edited.path("mods/old.lua")).unwrap(), b"player edit");
    assert!(!edited.path(".update/previous/1.0.0/mods/old.lua").exists());
    assert_eq!(edited.updater().status().installed.as_deref(), Some("2.0.0"));
}

#[test]
fn apply_is_refused_while_the_game_runs_or_cannot_be_checked() {
    let env = env();
    for state in [GameState::Running, GameState::Unknown] {
        env.game.set(state);
        assert!(env.updater().apply().is_err());
        assert!(env.updater().revert().is_err());
        assert!(env.updater().repair().is_err());
    }
    assert_eq!(env.files(), old_set(&env));
}

#[test]
fn applying_with_nothing_newer_is_refused() {
    let env = env_with(release("1.0.0", &v1_files()));
    assert!(env.updater().apply().is_err());
    assert_eq!(env.files(), old_set(&env));
}

/// Runs `op` once to count its steps and see the finished state, then once
/// per step with a crash there and checks that the next start leaves either
/// the old or the new set, never a mix.
fn crash_matrix(
    prepare: fn(&Env),
    op: fn(&Env, &mut Fuse) -> Result<Outcome>,
    from: fn(&Env) -> BTreeMap<String, Vec<u8>>,
    to: fn(&Env) -> BTreeMap<String, Vec<u8>>,
) {
    let probe = env();
    prepare(&probe);
    let mut fuse = Fuse::default();
    op(&probe, &mut fuse).unwrap();
    let steps = fuse.steps();
    assert!(steps > 8);
    assert_eq!(probe.files(), to(&probe));

    let mut finished_at = None;
    for n in 0..steps {
        let env = env();
        prepare(&env);
        let mut fuse = Fuse::crash_at(n);
        assert!(op(&env, &mut fuse).is_err(), "step {n}");
        startup(&env.folder, STOPPED);
        let now = env.files();
        let is_old = now == from(&env);
        let is_new = now == to(&env);
        assert!(is_old != is_new, "step {n} left a mixed set");
        match (is_new, finished_at) {
            (true, None) => finished_at = Some(n),
            (false, Some(first)) => panic!("step {n} is old again after step {first} finished"),
            _ => {}
        }
        leftovers_gone(&env);
        if is_old {
            op(&env, &mut Fuse::default()).unwrap();
            assert_eq!(env.files(), to(&env), "rerun after step {n}");
        }
    }
    assert!(finished_at.is_some_and(|n| n > 0), "the swap never committed");
}

#[test]
fn a_crash_at_any_step_of_an_update_leaves_the_old_or_the_new_set() {
    crash_matrix(
        |_| {},
        |env, fuse| env.updater().apply_with(fuse),
        old_set,
        new_set,
    );
}

#[test]
fn a_crash_at_any_step_of_a_revert_leaves_the_old_or_the_new_set() {
    crash_matrix(
        |env| {
            env.updater().apply().unwrap();
        },
        |env, fuse| env.updater().revert_with(fuse),
        new_set,
        old_set,
    );
}

#[cfg(windows)]
#[test]
fn a_locked_file_makes_apply_roll_back_cleanly() {
    let env = env();
    let guard = lock(&env.path(LAUNCHER_FILE));
    let err = env.updater().apply().unwrap_err();
    assert!(err.to_string().contains(LAUNCHER_FILE), "{err}");
    drop(guard);
    assert_eq!(env.files(), old_set(&env));
    leftovers_gone(&env);
    assert_eq!(env.updater().status().previous, None);
    env.updater().apply().unwrap();
    assert_eq!(env.files(), new_set(&env));
}

#[test]
fn revert_restores_the_old_set_once() {
    let env = env();
    env.updater().apply().unwrap();
    let outcome = env.updater().revert().unwrap();
    assert_eq!(outcome.version, "1.0.0");
    assert_eq!(env.files(), old_set(&env));
    leftovers_gone(&env);
    assert_eq!(env.updater().status().installed.as_deref(), Some("1.0.0"));
    assert_eq!(env.updater().status().previous, None);
    assert!(env.updater().revert().is_err());
    env.updater().apply().unwrap();
    assert_eq!(env.files(), new_set(&env));
}

#[test]
fn revert_keeps_player_edits_to_retired_files_and_refuses_damaged_copies() {
    let env = env();
    std::fs::write(env.path("mods/old.lua"), "player edit").unwrap();
    env.updater().apply().unwrap();
    env.updater().revert().unwrap();
    assert_eq!(std::fs::read(env.path("mods/old.lua")).unwrap(), b"player edit");

    let env = self::env();
    env.updater().apply().unwrap();
    std::fs::write(env.path(&format!(".update/previous/1.0.0/{GAME_FILE}")), "bad").unwrap();
    let err = env.updater().revert().unwrap_err();
    assert!(err.to_string().contains("damaged"));
    assert_eq!(env.files(), new_set(&env));
}

#[test]
fn an_update_replaces_the_older_revert_point() {
    let env = env();
    env.updater().apply().unwrap();
    let v3 = release("3.0.0", &[(GAME_FILE, "exe3"), (LAUNCHER_FILE, "launcher2")]);
    env.http.serve(&v3);
    env.updater().apply().unwrap();
    assert_eq!(env.updater().status().previous.as_deref(), Some("2.0.0"));
    assert!(!env.path(".update/previous/1.0.0").exists());
}

#[test]
fn verify_lists_missing_and_changed_files() {
    let env = env();
    assert_eq!(env.updater().verify().unwrap(), Report { checked: 5, missing: vec![], changed: vec![] });
    std::fs::remove_file(env.path("data/keep.bin")).unwrap();
    std::fs::write(env.path("mods/a.lua"), "a2").unwrap();
    std::fs::write(env.path(GAME_FILE), "exe9").unwrap();
    let report = env.updater().verify().unwrap();
    assert_eq!(report.missing, vec!["data/keep.bin"]);
    assert_eq!(report.changed, vec!["mods/a.lua", GAME_FILE]);
}

#[test]
fn repair_restores_only_the_listed_files() {
    let env = env();
    std::fs::write(env.path("mods/a.lua"), "corrupt").unwrap();
    std::fs::remove_file(env.path("data/keep.bin")).unwrap();
    std::fs::write(env.path("mods/player.lua"), "still mine").unwrap();
    #[cfg(windows)]
    let guard = lock(&env.path(GAME_FILE));
    let outcome = env.updater().repair().unwrap();
    assert_eq!(outcome.message, "Restored 2 file(s).");
    #[cfg(windows)]
    drop(guard);
    let mut want = old_set(&env);
    want.insert("mods/player.lua".into(), b"still mine".to_vec());
    assert_eq!(env.files(), want);
    leftovers_gone(&env);
    assert_eq!(env.updater().verify().unwrap().changed, Vec::<String>::new());
    // Repair is not a revert point.
    assert_eq!(env.updater().status().previous, None);
}

#[test]
fn repair_with_nothing_wrong_downloads_nothing() {
    let env = env();
    let before = env.http.get_count();
    assert_eq!(env.updater().repair().unwrap().message, "All files are intact.");
    assert_eq!(env.http.get_count(), before);
}

#[test]
fn repair_refuses_a_republished_version_that_differs() {
    let env = env();
    std::fs::write(env.path("mods/a.lua"), "corrupt").unwrap();
    let altered = release("1.0.0", &[(GAME_FILE, "other")]);
    env.http.serve(&altered);
    assert!(env.updater().repair().is_err());
    assert_eq!(std::fs::read(env.path("mods/a.lua")).unwrap(), b"corrupt");
}

#[test]
fn bad_archives_are_rejected_and_nothing_is_changed() {
    type Tweak = fn(&str, &mut Vec<(String, Vec<u8>)>);
    let cases: Vec<(&str, Tweak)> = vec![
        ("escaping entry", |root, e| {
            e.push((format!("{root}/../evil.txt"), b"x".to_vec()))
        }),
        ("entry outside the root", |_, e| e.push(("other/x.txt".into(), b"x".to_vec()))),
        ("absolute entry", |_, e| e.push(("/evil.txt".into(), b"x".to_vec()))),
        ("backslash entry", |root, e| {
            e.push((format!("{root}/mods\\evil.lua"), b"x".to_vec()))
        }),
        ("extra file", |root, e| e.push((format!("{root}/extra.txt"), b"x".to_vec()))),
        ("protected folder", |root, e| {
            e.push((format!("{root}/userdata/launcher.toml"), b"x".to_vec()))
        }),
        ("missing file", |root, e| {
            e.retain(|(n, _)| n != &format!("{root}/data/keep.bin"))
        }),
        ("same size, wrong bytes", |root, e| {
            for (n, b) in e.iter_mut() {
                if n == &format!("{root}/mods/new.lua") {
                    *b = b"NEW2".to_vec();
                }
            }
        }),
        ("longer than listed", |root, e| {
            for (n, b) in e.iter_mut() {
                if n == &format!("{root}/mods/new.lua") {
                    b.push(b'!');
                }
            }
        }),
        ("archive without its manifest", |root, e| {
            e.retain(|(n, _)| n != &format!("{root}/rerevved-release.json"))
        }),
    ];
    for (label, tweak) in cases {
        let env = env_with(build("2.0.0", &v2_files(), tweak));
        let err = env.updater().apply();
        assert!(err.is_err(), "{label} was accepted");
        assert_eq!(env.files(), old_set(&env), "{label}");
        assert!(!env.path("evil.txt").exists(), "{label}");
        assert!(!env.dir.path().parent().unwrap().join("evil.txt").exists(), "{label}");
        leftovers_gone(&env);
    }
}

#[test]
fn a_symlink_entry_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join(if cfg!(windows) { "a.zip" } else { "a.tar.gz" });
    std::fs::write(&archive, testkit::symlink_archive()).unwrap();
    let release = manifest::parse_release(&release("2.0.0", &[("a", "b")]).asset).unwrap();
    let release = Release { root: "r".into(), ..release };
    let staged = dir.path().join("staged");
    std::fs::create_dir(&staged).unwrap();
    let err = stage::extract(&archive, &release, &staged, &|_| {}).unwrap_err();
    assert!(err.to_string().contains("not a regular file"), "{err}");
}

#[test]
fn a_tampered_download_is_discarded() {
    let env = env();
    let mut zip = env.v2.zip.clone();
    let last = zip.len() / 2;
    zip[last] ^= 0xff;
    env.http.replace_archive("2.0.0", &zip);
    let err = env.updater().apply().unwrap_err();
    assert!(err.to_string().contains("does not match"), "{err}");
    assert_eq!(env.files(), old_set(&env));
    leftovers_gone(&env);

    let env = self::env();
    let mut longer = env.v2.zip.clone();
    longer.push(0);
    env.http.replace_archive("2.0.0", &longer);
    assert!(env.updater().apply().is_err());
    assert_eq!(env.files(), old_set(&env));
}

#[test]
fn an_unfinished_journal_blocks_new_work_until_startup() {
    let env = env();
    let mut fuse = Fuse::crash_at(3);
    assert!(env.updater().apply_with(&mut fuse).is_err());
    let err = env.updater().apply().unwrap_err();
    assert!(err.to_string().contains("Restart the launcher"));
    assert!(startup(&env.folder, STOPPED).unwrap().contains("undone"));
    assert_eq!(env.files(), old_set(&env));
    env.updater().apply().unwrap();
    assert_eq!(env.files(), new_set(&env));
}

#[cfg(windows)]
#[test]
fn leftovers_that_could_not_be_deleted_are_retried_at_startup() {
    let env = env();
    let stuck = env.path(".update/trash/old/stuck.bin");
    std::fs::create_dir_all(stuck.parent().unwrap()).unwrap();
    std::fs::write(&stuck, "x").unwrap();
    let guard = lock(&stuck);
    startup(&env.folder, STOPPED);
    assert!(stuck.exists());
    drop(guard);
    startup(&env.folder, STOPPED);
    assert!(!stuck.exists());
}

#[test]
fn a_damaged_journal_is_reported_and_kept() {
    let env = env();
    std::fs::create_dir_all(env.path(".update")).unwrap();
    std::fs::write(env.path(".update/journal.json"), "{").unwrap();
    assert!(startup(&env.folder, STOPPED).unwrap().contains("could not be finished"));
    assert!(env.path(".update/journal.json").exists());
    assert_eq!(env.files(), old_set(&env));
}

#[test]
fn testkit_release_matches_its_own_manifest() {
    let fake = release("2.0.0", &v2_files());
    let parsed = manifest::parse_release(&fake.asset).unwrap();
    assert_eq!(parsed.manifest.files.len(), 5);
    assert_eq!(testkit::archive_url("2.0.0"), parsed.archive_url());
}

#[test]
fn a_crash_while_cleaning_up_after_a_rollback_still_leaves_the_old_set() {
    let mut failures = 0;
    for failed_at in 0.. {
        let probe = env();
        let mut fuse = Fuse::fail_at(failed_at);
        let outcome = probe.updater().apply_with(&mut fuse);
        let error = outcome.err();
        if error.is_none() || probe.files() == new_set(&probe) {
            break;
        }
        assert!(
            fuse.steps() > failed_at,
            "failure at step {failed_at} did not reach the requested fuse step: {:?}",
            error
        );
        assert_eq!(probe.files(), old_set(&probe), "failure at step {failed_at}");
        failures += 1;
        for crash_at in (failed_at + 1)..fuse.steps() {
            let env = env();
            let mut fuse = Fuse::fail_at(failed_at).then_crash_at(crash_at);
            assert!(env.updater().apply_with(&mut fuse).is_err());
            startup(&env.folder, STOPPED);
            assert_eq!(env.files(), old_set(&env), "failure {failed_at}, crash {crash_at}");
            leftovers_gone(&env);
            env.updater().apply().unwrap();
            assert_eq!(env.files(), new_set(&env), "rerun after {failed_at}/{crash_at}");
        }
    }
    assert!(failures > 8);
}

#[test]
fn a_game_that_starts_before_the_first_move_stops_the_swap() {
    let env = env();
    let calls = Cell::new(0);
    let game = || {
        calls.set(calls.get() + 1);
        if calls.get() == 1 {
            STOPPED
        } else {
            GameState::Running
        }
    };
    let updater = Updater {
        folder: &env.folder,
        http: &env.http,
        progress: &|_| {},
        game: &game,
    };
    let err = updater.apply().unwrap_err();
    assert!(err.to_string().contains("Close ReRevved"), "{err}");
    assert_eq!(env.files(), old_set(&env));
    leftovers_gone(&env);
}

#[test]
fn recovery_waits_while_the_game_runs() {
    let env = env();
    let mut fuse = Fuse::crash_at(4);
    assert!(env.updater().apply_with(&mut fuse).is_err());
    let note = startup(&env.folder, GameState::Running).unwrap();
    assert!(note.contains("when ReRevved is closed"));
    assert!(needs_settling(&env.folder));
    assert!(startup(&env.folder, STOPPED).unwrap().contains("undone"));
    assert!(!needs_settling(&env.folder));
}

#[test]
fn a_file_the_release_adds_over_a_player_file_refuses_the_update() {
    let env = env();
    std::fs::write(env.path("mods/new.lua"), "mine").unwrap();
    let err = env.updater().apply().unwrap_err().to_string();
    assert!(err.contains("mods/new.lua") && err.contains("Move it out"), "{err}");
    assert_eq!(std::fs::read(env.path(GAME_FILE)).unwrap(), b"exe1");
    assert_eq!(std::fs::read(env.path("mods/new.lua")).unwrap(), b"mine");
    assert!(!env.path(".update/previous/1.0.0").exists());
    leftovers_gone(&env);
}

#[test]
fn unchanged_files_are_checked_and_reinstalled_when_edited_or_missing() {
    let env = env();
    std::fs::write(env.path("mods/a.lua"), "a-edit").unwrap();
    std::fs::remove_file(env.path("data/keep.bin")).unwrap();
    env.updater().apply().unwrap();
    assert_eq!(std::fs::read(env.path("mods/a.lua")).unwrap(), b"a1");
    assert_eq!(std::fs::read(env.path("data/keep.bin")).unwrap(), b"keep");
    assert_eq!(std::fs::read(env.path(".update/previous/1.0.0/mods/a.lua")).unwrap(), b"a-edit");
    env.updater().revert().unwrap();
    assert_eq!(std::fs::read(env.path("mods/a.lua")).unwrap(), b"a-edit");
    assert!(!env.path("data/keep.bin").exists());
}

#[test]
fn a_revert_restores_what_the_player_had_not_the_release_copy() {
    let env = env();
    std::fs::write(env.path(GAME_FILE), "exe1-edited").unwrap();
    env.updater().apply().unwrap();
    assert_eq!(
        std::fs::read(env.path(&format!(".update/previous/1.0.0/{GAME_FILE}"))).unwrap(),
        b"exe1-edited"
    );
    env.updater().revert().unwrap();
    assert_eq!(std::fs::read(env.path(GAME_FILE)).unwrap(), b"exe1-edited");

    let env = self::env();
    std::fs::write(env.path(GAME_FILE), "exe1-edited").unwrap();
    env.updater().apply().unwrap();
    std::fs::write(env.path(&format!(".update/previous/1.0.0/{GAME_FILE}")), "tampered").unwrap();
    assert!(env.updater().revert().is_err());
    assert_eq!(env.files(), new_set(&env));
}

#[test]
fn a_missing_backup_refuses_the_revert_and_keeps_the_revert_point() {
    let env = env();
    env.updater().apply().unwrap();
    std::fs::remove_file(env.path(".update/previous/1.0.0/mods/old.lua")).unwrap();
    let err = env.updater().revert().unwrap_err().to_string();
    assert!(err.contains("mods/old.lua"), "{err}");
    assert_eq!(env.files(), new_set(&env));
    assert_eq!(env.updater().status().previous.as_deref(), Some("1.0.0"));
    assert!(env.path(&format!(".update/previous/1.0.0/{GAME_FILE}")).exists());
}

#[cfg(windows)]
fn junction(link: &std::path::Path, target: &std::path::Path) {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link.to_string_lossy().replace('/', "\\"))
        .arg(target.to_string_lossy().replace('/', "\\"))
        .output()
        .unwrap();
    assert!(status.status.success(), "mklink failed");
}

#[cfg(windows)]
fn outside() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("canary.txt"), "keep me").unwrap();
    dir
}

#[cfg(windows)]
fn untouched(dir: &tempfile::TempDir) {
    let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
    assert_eq!(names.len(), 1);
    assert_eq!(std::fs::read(dir.path().join("canary.txt")).unwrap(), b"keep me");
}

#[cfg(windows)]
#[test]
fn an_update_folder_that_is_a_junction_is_never_used() {
    let env = env();
    let out = outside();
    junction(&env.path(".update"), out.path());
    let note = startup(&env.folder, STOPPED).unwrap();
    assert!(note.contains("junction"), "{note}");
    assert!(env.updater().apply().is_err());
    assert!(env.updater().check().note.is_some());
    untouched(&out);
    std::fs::remove_dir(env.path(".update")).unwrap();
    assert_eq!(startup(&env.folder, STOPPED), None);
}

#[cfg(windows)]
#[test]
fn a_previous_folder_that_is_a_junction_is_never_used() {
    let env = env();
    let out = outside();
    std::fs::create_dir_all(env.path(".update")).unwrap();
    junction(&env.path(".update/previous"), out.path());
    assert!(env.updater().apply().is_err());
    assert_eq!(env.updater().status().previous, None);
    assert!(startup(&env.folder, STOPPED).unwrap().contains("junction"));
    assert_eq!(env.files(), old_set(&env));
    untouched(&out);
    std::fs::remove_dir(env.path(".update/previous")).unwrap();
    startup(&env.folder, STOPPED);
}

#[cfg(windows)]
#[test]
fn a_junction_inside_a_leftover_staging_folder_is_not_followed() {
    let env = env();
    let out = outside();
    std::fs::create_dir_all(env.path(".update/staged")).unwrap();
    std::fs::write(env.path(".update/staged/leftover.bin"), "x").unwrap();
    junction(&env.path(".update/staged/inner"), out.path());
    let note = startup(&env.folder, STOPPED).unwrap();
    assert!(note.contains("junction"), "{note}");
    untouched(&out);
    assert!(!env.path(".update/staged").exists());
}

#[cfg(windows)]
#[test]
fn a_part_path_that_is_a_junction_is_replaced_not_followed() {
    let env = env();
    let out = outside();
    std::fs::create_dir_all(env.path(".update")).unwrap();
    junction(
        &env.path(&format!(
            ".update/rerevved-v2.0.0-{}{}",
            manifest::PLATFORM,
            if cfg!(windows) { ".zip.part" } else { ".tar.gz.part" }
        )),
        out.path(),
    );
    env.updater().apply().unwrap();
    assert_eq!(env.files(), new_set(&env));
    untouched(&out);
}

#[test]
fn a_missing_backup_stops_the_rollback_and_blocks_launch() {
    let env = env();
    let backup = env.path(&format!(".update/previous/1.0.0/{GAME_FILE}"));
    // The backup of the first replaced file disappears after its move. A
    // later move then fails and forces the rollback.
    let mut fuse = Fuse::fail_at(8).at_step(6, move || {
        std::fs::remove_file(&backup).unwrap();
    });
    let err = env.updater().apply_with(&mut fuse).unwrap_err().to_string();
    assert!(err.contains(GAME_FILE), "{err}");
    let journal = std::fs::read_to_string(env.path(".update/journal.json")).unwrap();
    assert!(journal.contains("\"failed\""), "{journal}");
    assert!(!journal.contains("rolled_back"));
    assert!(env.path(".update/staged").exists());
    // The new file stays in place rather than being moved to staging with no
    // backup to put back.
    assert_eq!(std::fs::read(env.path(GAME_FILE)).unwrap(), b"exe2");
    assert!(launch_blocked_in(&env.folder).is_some());
    let note = startup(&env.folder, STOPPED).unwrap();
    assert!(note.contains("could not be undone"), "{note}");
    assert!(env.path(".update/journal.json").exists());
    assert!(env.updater().apply().is_err());
}

#[test]
fn launch_is_blocked_while_a_journal_exists() {
    let env = env();
    assert_eq!(launch_blocked_in(&env.folder), None);
    let mut fuse = Fuse::crash_at(4);
    assert!(env.updater().apply_with(&mut fuse).is_err());
    assert!(launch_blocked_in(&env.folder).unwrap().contains("did not finish"));
    startup(&env.folder, STOPPED);
    assert_eq!(launch_blocked_in(&env.folder), None);
}

#[test]
fn a_journal_that_points_outside_the_update_folder_is_not_trusted() {
    let env = env();
    let mut fuse = Fuse::crash_at(4);
    assert!(env.updater().apply_with(&mut fuse).is_err());
    let path = env.path(".update/journal.json");
    let journal = std::fs::read_to_string(&path).unwrap();
    let game_quote = format!("\"{GAME_FILE}\"");
    for (from, to) in [
        ("\"source_dir\": \".update/staged\"", "\"source_dir\": \"userdata\""),
        (game_quote.as_str(), "\"../outside.exe\""),
        ("\"mods/new.lua\"", "\"userdata/saves/slot1.sav\""),
    ] {
        assert!(journal.contains(from), "{from}");
        std::fs::write(&path, journal.replace(from, to)).unwrap();
        let note = startup(&env.folder, STOPPED).unwrap();
        assert!(note.contains("cannot be trusted"), "{to}: {note}");
        assert!(path.exists());
    }
    std::fs::write(&path, &journal).unwrap();
    assert!(startup(&env.folder, STOPPED).unwrap().contains("undone"));
}

#[test]
fn the_running_launcher_is_never_retired_when_a_release_drops_it() {
    let env = env_with(release(
        "2.0.0",
        &[(GAME_FILE, "exe2"), ("mods/a.lua", "a1"), ("data/keep.bin", "keep")],
    ));
    let outcome = env.updater().apply().unwrap();
    assert!(!outcome.restart);
    assert_eq!(std::fs::read(env.path(LAUNCHER_FILE)).unwrap(), b"launcher1");
    assert!(!env.path(&format!(".update/previous/1.0.0/{LAUNCHER_FILE}")).exists());
    assert!(!env.path("mods/old.lua").exists());
    env.updater().revert().unwrap();
    assert_eq!(std::fs::read(env.path(LAUNCHER_FILE)).unwrap(), b"launcher1");
    assert_eq!(env.files(), old_set(&env));
}

#[cfg(windows)]
#[test]
fn a_junction_inside_the_revert_folder_stops_recovery_and_keeps_the_journal() {
    let env = env();
    let out = outside();
    // Crash right after mods/old.lua went into the revert folder.
    let mut fuse = Fuse::crash_at(6);
    assert!(env.updater().apply_with(&mut fuse).is_err());
    let saved = env.path(".update/previous/1.0.0/mods");
    assert!(saved.join("old.lua").exists());
    let moved = env.path("moved-mods");
    std::fs::rename(&saved, &moved).unwrap();
    junction(&saved, out.path());
    let note = startup(&env.folder, STOPPED).unwrap();
    assert!(note.contains("junction"), "{note}");
    assert!(env.path(".update/journal.json").exists());
    assert!(moved.join("old.lua").exists());
    assert!(launch_blocked_in(&env.folder).is_some());
    untouched(&out);
    std::fs::remove_dir(&saved).unwrap();
    std::fs::rename(&moved, &saved).unwrap();
    assert!(startup(&env.folder, STOPPED).unwrap().contains("undone"));
    assert_eq!(env.files(), old_set(&env));
}

fn assert_failed_and_blocked(env: &Env) {
    let journal = std::fs::read_to_string(env.path(".update/journal.json")).unwrap();
    assert!(journal.contains("\"failed\""), "{journal}");
    assert!(env.path(".update/staged").exists());
    assert!(launch_blocked_in(&env.folder).is_some());
    assert!(startup(&env.folder, STOPPED).unwrap().contains("could not be undone"));
}

#[test]
fn an_update_backup_changed_before_the_rollback_blocks_it() {
    let env = env();
    let backup = env.path(&format!(".update/previous/1.0.0/{GAME_FILE}"));
    // The backup is rewritten after its move. A later move then fails.
    let mut fuse = Fuse::fail_at(8).at_step(6, move || std::fs::write(&backup, "tampered").unwrap());
    assert!(env.updater().apply_with(&mut fuse).is_err());
    assert_failed_and_blocked(&env);
    assert_eq!(std::fs::read(env.path(GAME_FILE)).unwrap(), b"exe2");
}

#[test]
fn a_backup_changed_while_its_replacement_is_still_staged_blocks_the_rollback() {
    let env = env();
    let backup = env.path(&format!(".update/previous/1.0.0/{GAME_FILE}"));
    // Step 3 is the install of the game executable, right after its backup move.
    let mut fuse = Fuse::fail_at(3).at_step(3, move || std::fs::write(&backup, "tampered").unwrap());
    assert!(env.updater().apply_with(&mut fuse).is_err());
    assert_failed_and_blocked(&env);
}

#[test]
fn a_repair_backup_changed_before_the_rollback_blocks_it() {
    let env = env();
    std::fs::write(env.path("mods/a.lua"), "corrupt").unwrap();
    let backup = env.path(".update/discard/mods/a.lua");
    let mut fuse = Fuse::fail_at(3).at_step(3, move || std::fs::write(&backup, "tampered").unwrap());
    assert!(env.updater().repair_with(&mut fuse).is_err());
    assert_failed_and_blocked(&env);
}

#[test]
fn an_interrupted_update_is_reported_as_pending_not_as_unupdatable() {
    let env = env();
    // Crash after the manifest moved aside: the folder has no manifest now.
    let mut fuse = Fuse::crash_at(9);
    assert!(env.updater().apply_with(&mut fuse).is_err());
    assert!(!env.path("rerevved-release.json").exists());
    let info = env.updater().status();
    assert!(info.pending);
    assert_eq!(info.cannot_update, None);
    startup(&env.folder, STOPPED);
    let info = env.updater().status();
    assert!(!info.pending);
    assert_eq!(info.installed.as_deref(), Some("1.0.0"));
}

#[test]
fn a_release_that_lists_the_launcher_again_updates_normally() {
    let env = env();
    let without: Vec<_> = v1_files()
        .into_iter()
        .filter(|(p, _)| *p != LAUNCHER_FILE)
        .collect();
    install(env.dir.path(), &release("1.0.0", &without));
    assert_eq!(std::fs::read(env.path(LAUNCHER_FILE)).unwrap(), b"launcher1");
    let outcome = env.updater().apply().unwrap();
    assert!(outcome.restart);
    assert_eq!(std::fs::read(env.path(LAUNCHER_FILE)).unwrap(), b"launcher2");
    assert_eq!(
        std::fs::read(env.path(&format!(".update/previous/1.0.0/{LAUNCHER_FILE}"))).unwrap(),
        b"launcher1"
    );
}

#[cfg(windows)]
#[test]
fn a_journal_that_is_a_link_is_a_failed_state_that_deletes_nothing() {
    let env = env();
    let out = outside();
    std::fs::create_dir_all(env.path(".update")).unwrap();
    junction(&env.path(".update/journal.json"), out.path());
    let note = startup(&env.folder, STOPPED).unwrap();
    assert!(note.contains("journal"), "{note}");
    assert!(launch_blocked_in(&env.folder).is_some());
    untouched(&out);
    std::fs::remove_dir(env.path(".update/journal.json")).unwrap();

    // A dangling file symlink, where this account may create one.
    let link = env.path(".update/journal.json");
    if std::os::windows::fs::symlink_file(env.path("missing-target"), &link).is_ok() {
        let note = startup(&env.folder, STOPPED).unwrap();
        assert!(note.contains("journal"), "{note}");
        assert!(launch_blocked_in(&env.folder).is_some());
        std::fs::remove_file(&link).unwrap();
    }
    assert_eq!(startup(&env.folder, STOPPED), None);
}

#[cfg(windows)]
#[test]
fn a_junction_under_a_saved_path_stops_the_revert_before_it_hashes_anything() {
    let env = env();
    env.updater().apply().unwrap();
    let out = outside();
    let saved = env.path(".update/previous/1.0.0/mods");
    let moved = env.path("moved-mods");
    std::fs::rename(&saved, &moved).unwrap();
    junction(&saved, out.path());
    let err = env.updater().revert().unwrap_err().to_string();
    assert!(err.contains("junction"), "{err}");
    assert_eq!(env.files().get("mods/old.lua"), None);
    untouched(&out);
    std::fs::remove_dir(&saved).unwrap();
}
