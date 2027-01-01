//! The account file, shared with the `blink` CLI.
#![allow(clippy::unwrap_used)]

use std::{fs, path::Path, sync::Arc};

use blinkcode_account::{
    AccountError, ActiveProfile, Environment, KeyRequest, KeySource, NoKey, Profile, Profiles, choose_key,
};
use blinkcode_protocol::Secret;
use tempfile::TempDir;

const ONE: &str = "blnk_ak_1111111111111111one1";
const TWO: &str = "blnk_ak_2222222222222222two2";
const LIMITED: &str = "blnk_oa_3333333333333333oa33";

fn home() -> (TempDir, Profiles) {
    let home = tempfile::tempdir().unwrap();
    let profiles = Profiles::at(home.path().join(".config/blink/config.toml"));
    (home, profiles)
}

fn with_file(text: &str) -> (TempDir, Profiles) {
    let (home, profiles) = home();
    fs::create_dir_all(profiles.path().parent().unwrap()).unwrap();
    fs::write(profiles.path(), text).unwrap();
    (home, profiles)
}

fn profile(name: &str, key: &str, workspace: Option<&str>) -> Profile {
    Profile { name: name.into(), key: Secret::new(key), workspace_id: workspace.map(Into::into) }
}

fn text(profiles: &Profiles) -> String {
    fs::read_to_string(profiles.path()).unwrap()
}

/// What `blink login` 0.20.1 left in a file that already had a second profile and a key it doesn't know.
const WRITTEN_BY_THE_CLI: &str = include_str!("fixtures/written-by-blink-0.20.1.toml");

#[test]
fn reads_what_the_cli_writes_and_changes_only_its_own_lines() {
    let (_home, profiles) = with_file(WRITTEN_BY_THE_CLI);
    let before = [profile("work", TWO, Some("wsp_two")), profile("default", ONE, Some("wsp_one"))];
    assert_eq!(profiles.list().unwrap(), before);

    profiles.save(&profile("default", TWO, None)).unwrap();
    let expected = WRITTEN_BY_THE_CLI.replacen(ONE, TWO, 1).replacen("workspace_id = \"wsp_one\"", "", 1);
    assert_eq!(text(&profiles), expected, "a pasted key leaves no old workspace behind");
    profiles.save(&before[1]).unwrap();
    assert_eq!(profiles.list().unwrap(), before);
}

/// MODEL-291
#[test]
fn other_profiles_comments_and_unknown_keys_survive() {
    let (_home, profiles) = with_file(
        "# mine\n[default]\napi_key = \"blnk_ak_1111111111111111one1\"\ncolor = \"red\"\n\n# keep\n[work]\napi_key = \"x\"\n",
    );
    profiles.save(&profile("default", TWO, Some("wsp_2"))).unwrap();
    assert_eq!(
        text(&profiles),
        "# mine\n[default]\napi_key = \"blnk_ak_2222222222222222two2\"\ncolor = \"red\"\nworkspace_id = \"wsp_2\"\n\n# keep\n[work]\napi_key = \"x\"\n"
    );
    assert!(profiles.remove("default").unwrap());
    assert_eq!(text(&profiles), "# mine\n# keep\n[work]\napi_key = \"x\"\n");
    assert!(!profiles.remove("default").unwrap());
}

/// MODEL-292
#[test]
fn odd_files_are_read_like_the_cli_reads_them() {
    let key = |text: &str| with_file(text).1.get("default").unwrap().map(|p| p.key.expose().to_owned());
    let one = Some(ONE.to_owned());
    assert_eq!(key(&format!("\u{feff}[default]\r\napi_key = \"{ONE}\"\r\n")), one, "a mark and CRLF");
    assert_eq!(key(&format!("api_key={ONE}")), one, "no header, no quotes, no line end");
    assert_eq!(key(&format!("[default]\napi_key = \"old\"\n[default]\napi_key = \"{ONE}\"\n")), one, "twice");
    assert_eq!(
        key(&format!("[default]\napi_key = \"{ONE}\" # mine\n")),
        None,
        "the CLI can't read this either"
    );
    assert_eq!(key("[default]\napi_key = \"\"\n"), None);
    assert_eq!(key(""), None);

    let (_home, twice) = with_file("[default]\napi_key = \"a\"\n[default]\napi_key = \"b\"\n");
    twice.save(&profile("default", ONE, None)).unwrap();
    assert_eq!(text(&twice), format!("[default]\n[default]\napi_key = \"{ONE}\"\n"));

    let (_home, binary) = with_file("");
    fs::write(binary.path(), b"[default]\n\xff\xfe").unwrap();
    let error = binary.save(&profile("default", ONE, None)).unwrap_err().to_string();
    assert!(error.contains("config.toml") && error.contains("not a text file"), "{error}");
    assert_eq!(
        fs::read(binary.path()).unwrap(),
        b"[default]\n\xff\xfe",
        "what we can't read we don't replace"
    );
}

/// MODEL-292
#[cfg(unix)]
#[test]
fn the_file_is_private_and_a_link_stays_a_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let (home, profiles) = with_file("[work]\napi_key = \"x\"\n");
    let real = home.path().join("dotfiles.toml");
    fs::rename(profiles.path(), &real).unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o644)).unwrap();
    symlink(&real, profiles.path()).unwrap();

    profiles.save(&profile("default", ONE, None)).unwrap();
    assert!(fs::symlink_metadata(profiles.path()).unwrap().is_symlink());
    assert_eq!(mode(&real), 0o600);
    assert_eq!(mode(profiles.path().parent().unwrap()), 0o700);
    assert_eq!(profiles.list().unwrap().len(), 2);

    let folder = profiles.path().parent().unwrap();
    let mut names: Vec<_> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, [".blinkcode.lock", "config.toml"], "no copy of a key is left behind");
}

/// MODEL-292
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_written_is_named() {
    let (home, _) = home();
    fs::write(home.path().join("blocked"), "a file where a folder should be").unwrap();
    let path = home.path().join("blocked/config.toml");
    let error = Profiles::at(&path).save(&profile("default", ONE, None)).unwrap_err().to_string();
    assert!(error.contains(path.to_str().unwrap()), "{error}");
}

#[test]
fn nothing_that_breaks_the_file_can_be_saved() {
    let (_home, profiles) = home();
    for name in ["", "a b", "a]\n[b", "__proto__", "-x"] {
        let error = profiles.save(&profile(name, ONE, None)).unwrap_err();
        assert!(matches!(error, AccountError::ProfileName(_)), "{name:?}: {error}");
    }
    assert!(profiles.save(&profile("a", "blnk_ak_\"\nx = \"y", None)).is_err());
    assert!(profiles.save(&profile("a", ONE, Some("w\"\n"))).is_err());
    assert!(matches!(
        profiles.save(&profile("default", LIMITED, None)).unwrap_err(),
        AccountError::NotForTheSharedProfile
    ));
    assert!(!profiles.path().exists());
    profiles.save(&profile(Profiles::AI_ONLY, LIMITED, None)).unwrap();
}

/// MODEL-291
#[test]
fn many_writers_lose_nothing() {
    let (_home, profiles) = home();
    let profiles = Arc::new(profiles);
    std::thread::scope(|scope| {
        for writer in 0..8 {
            let profiles = Arc::clone(&profiles);
            scope.spawn(move || {
                for round in 0..5 {
                    profiles.save(&profile(&format!("p{writer}-{round}"), ONE, None)).unwrap();
                    assert!(profiles.get(&format!("p{writer}-{round}")).unwrap().is_some());
                }
            });
        }
    });
    assert_eq!(profiles.list().unwrap().len(), 40);
}

fn choose(
    profiles: &Profiles,
    variable: Option<&str>,
    request: KeyRequest,
) -> Result<(String, KeySource, String), NoKey> {
    let environment: Environment = variable.map(|value| ("BLINK_API_KEY", value)).into_iter().collect();
    choose_key(&request, &environment, profiles).map(|chosen| {
        let words = chosen.explain();
        (chosen.key.expose().to_owned(), chosen.source, words)
    })
}

/// MODEL-297, MODEL-299
#[test]
fn the_command_line_wins_then_the_variable_then_the_profile() {
    let (_home, profiles) = home();
    profiles.save(&profile("default", ONE, Some("wsp_one"))).unwrap();
    let nothing = KeyRequest::default;

    let (key, source, words) = choose(&profiles, None, nothing()).unwrap();
    assert_eq!((key.as_str(), source), (ONE, KeySource::Profile("default".into())));
    assert_eq!(words, "Using the saved sign-in \"default\"");

    let (key, _, words) = choose(&profiles, Some(TWO), nothing()).unwrap();
    assert_eq!(key, TWO);
    assert_eq!(
        words,
        "Using the key from BLINK_API_KEY. It overrides the different key from the saved sign-in \"default\"."
    );
    let same = choose(&profiles, Some(ONE), nothing()).unwrap().2;
    assert_eq!(same, "Using the key from BLINK_API_KEY");

    let given = KeyRequest { key: Some(format!(" {LIMITED}\n")), ..nothing() };
    assert_eq!(choose(&profiles, Some(TWO), given).unwrap().1, KeySource::CommandLine);

    let printed = || KeyRequest { printed: Some(LIMITED.into()), ..nothing() };
    let (key, source, words) = choose(&profiles, None, printed()).unwrap();
    assert_eq!((key.as_str(), source), (LIMITED, KeySource::Helper));
    assert_eq!(
        words,
        "Using the key from apiKeyHelper. It overrides the different key from the saved sign-in \"default\"."
    );
    assert_eq!(choose(&profiles, Some(TWO), printed()).unwrap().1, KeySource::Variable);
    // One that can't be used is an error, and the saved sign-in doesn't pay in its place.
    let other = KeyRequest { printed: Some("sk-ant-0123456789".into()), ..nothing() };
    let error = choose(&profiles, None, other).unwrap_err().to_string();
    assert!(error.starts_with("apiKeyHelper: ") && !error.contains("0123456789"), "{error}");

    for empty in ["", " "] {
        assert_eq!(choose(&profiles, Some(empty), nothing()).unwrap().0, ONE);
    }
}

/// MODEL-302
#[test]
fn a_named_profile_that_is_gone_never_falls_back_to_another() {
    let (home, profiles) = home();
    let active = ActiveProfile::at(home.path().join("data/profile"));
    assert_eq!(active.get().unwrap(), None);
    profiles.save(&profile("default", ONE, None)).unwrap();
    profiles.save(&profile("work", TWO, None)).unwrap();
    active.set(Some("work")).unwrap();
    let switched = || KeyRequest { active: active.get().unwrap(), ..KeyRequest::default() };
    assert_eq!(choose(&profiles, None, switched()).unwrap().0, TWO);
    let asked = KeyRequest { profile: Some("default".into()), ..switched() };
    assert_eq!(choose(&profiles, None, asked).unwrap().0, ONE);

    profiles.remove("work").unwrap();
    let error = choose(&profiles, None, switched()).unwrap_err().to_string();
    assert_eq!(error, "No saved sign-in named \"work\". Saved sign-ins: default.");
    active.set(None).unwrap();
    active.set(None).unwrap();
    assert_eq!(choose(&profiles, None, switched()).unwrap().0, ONE);
}

#[test]
fn without_any_key_the_next_step_is_said() {
    let (_home, profiles) = home();
    let error = choose(&profiles, None, KeyRequest::default()).unwrap_err();
    assert_eq!(error.to_string(), "You're not signed in. Run `blinkcode login` or set BLINK_API_KEY.");
    let error =
        choose(&profiles, Some("blnk_sk_0123456789abcdef"), KeyRequest::default()).unwrap_err().to_string();
    assert!(
        error.starts_with("BLINK_API_KEY: That's a project's secret key and can't run models."),
        "{error}"
    );
    assert!(!error.contains("0123456789"));
}
