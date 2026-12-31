//! Gradle and Maven in the sandbox. Both can read what the person has already, and put what is new
//! into the cache of the project.

use std::{
    collections::BTreeSet,
    ffi::{CStr, CString, OsStr, OsString},
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use blinkcode_api::CommandRequest;

use crate::{environment::passed_on, plan::real, spawn::check, stand_in::StandIn};

/// `own` is the cache of this project, where its commands can write.
pub fn variables(
    project: &Path,
    own: &Path,
    request: &CommandRequest,
    stand_ins: &[StandIn],
) -> Vec<(OsString, OsString)> {
    let Some(home) = crate::private::home() else { return Vec::new() };
    // On Linux they lie over the originals already.
    let stand_ins = if cfg!(target_os = "macos") { stand_ins } else { &[] };
    let mut all = Vec::new();
    let mut args = maven(project, own, &home);
    if let Some(settings) = maven_settings(project, own, &home, &request.command, stand_ins) {
        // The script `mvnw` reads this one, when it brings a jar of its own.
        if passed_on("MAVEN_CONFIG").is_none() {
            all.push(("MAVEN_CONFIG".into(), settings.clone()));
        }
        args.push(settings);
    }
    if !args.is_empty() {
        let theirs = passed_on("MAVEN_ARGS");
        all.push((
            "MAVEN_ARGS".into(),
            theirs.into_iter().chain(args).collect::<Vec<_>>().join(" ".as_ref()),
        ));
    }
    let gradle = passed_on("GRADLE_USER_HOME").map_or_else(|| home.join(".gradle"), Into::into);
    if gradle.is_dir() {
        // Looking through all versions takes a while. So a new one is there for a command that says
        // Gradle, or in the next session.
        static SEEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
        let is_new = SEEN.lock().is_ok_and(|mut seen| seen.insert(own.to_owned()));
        let look = is_new || request.command.contains("gradle");
        all.extend(gradle_variables(own, &gradle, stand_ins, look));
    }
    if cfg!(target_os = "macos") && is_at_home(&[project, &request.cwd], &request.command) {
        all.push(only_ipv4());
    }
    all
}

/// Elsewhere a tool that happens to be written in Java would print a line that nobody expects.
fn is_at_home(folders: &[&Path], command: &str) -> bool {
    const SIGNS: &[&str] = &[
        "build.gradle",
        "build.gradle.kts",
        "settings.gradle",
        "settings.gradle.kts",
        "gradlew",
        "pom.xml",
        "mvnw",
        "build.sbt",
    ];
    // As in `cd android && ./gradlew test`.
    ["gradle", "mvn"].iter().any(|tool| command.contains(tool))
        || folders.iter().any(|folder| SIGNS.iter().any(|sign| folder.join(sign).exists()))
}

/// Java writes 127.0.0.1 as an address of IPv6, which the rules of macOS don't take for this
/// computer. Then Gradle doesn't start, and no program reaches a server of its own. Java has no
/// quieter way to be told: it says on standard error that it has read this.
fn only_ipv4() -> (OsString, OsString) {
    let mut options = OsString::from("-Djava.net.preferIPv4Stack=true");
    if let Some(theirs) = passed_on("JAVA_TOOL_OPTIONS") {
        options.push(" ");
        options.push(theirs);
    }
    ("JAVA_TOOL_OPTIONS".into(), options)
}

/// A second repository in front of the person's. Maven has that since 3.9, like the variable. An
/// older one reads neither, and goes on with the person's, where it can't write.
fn maven(project: &Path, own: &Path, home: &Path) -> Vec<OsString> {
    const PLACE: &str = "maven.repo.local";
    let theirs = home.join(".m2/repository");
    let sets = |name: &str| passed_on(name).is_some_and(|options| options.to_string_lossy().contains(PLACE));
    let is_moved = sets("MAVEN_ARGS")
        || sets("MAVEN_OPTS")
        || says(&home.join(".m2/settings.xml"), "<localRepository>")
        || says(&project.join(".mvn/maven.config"), PLACE);
    if is_moved || !theirs.is_dir() || has_space(own) || has_space(&theirs) {
        return Vec::new();
    }
    let places = [(PLACE, own.join("maven")), ("maven.repo.local.tail", theirs)];
    let arg = |(name, place)| {
        let mut arg = OsString::from(format!("-D{name}="));
        arg.push::<PathBuf>(place);
        arg
    };
    places.map(arg).into()
}

/// Maven doesn't start when it can't read the person's settings. It takes the first that are named,
/// so ours aren't, where the command or the project names some.
fn maven_settings(
    project: &Path,
    own: &Path,
    home: &Path,
    command: &str,
    stand_ins: &[StandIn],
) -> Option<OsString> {
    const FILE: &str = "maven-settings.xml";
    let place = real(&home.join(".m2/settings.xml"));
    let stand_in = stand_ins.iter().find(|own| own.place == place)?;
    let is_option = |word: &str| word == "-s" || word.starts_with("--settings");
    let is_named = command
        .split(['\n', ';', '&', '|'])
        .any(|part| part.contains("mvn") && part.split_whitespace().any(is_option))
        || passed_on("MAVEN_ARGS").is_some_and(|args| args.to_string_lossy().split(' ').any(is_option))
        || std::fs::read_to_string(project.join(".mvn/maven.config"))
            .is_ok_and(|config| config.split_whitespace().any(is_option));
    if is_named || has_space(own) {
        return None;
    }
    Folder::open(own).and_then(|folder| folder.write(FILE.as_ref(), &stand_in.text)).ok()?;
    let mut arg = OsString::from("-s ");
    arg.push(own.join(FILE));
    Some(arg)
}

fn says(file: &Path, what: &str) -> bool {
    std::fs::read_to_string(file).is_ok_and(|text| text.contains(what))
}

/// The script of Maven cuts its arguments at each space.
fn has_space(path: &Path) -> bool {
    path.as_os_str().as_bytes().iter().any(u8::is_ascii_whitespace)
}

/// `look`: also for the versions of Gradle that the person has.
fn gradle_variables(
    own: &Path,
    theirs: &Path,
    stand_ins: &[StandIn],
    look: bool,
) -> Vec<(OsString, OsString)> {
    // Without them the settings of the person don't count, and `gradlew` fetches Gradle anew.
    let _ = link(own, theirs, stand_ins, look);
    let mut all = vec![("GRADLE_USER_HOME".into(), own.join("gradle").into())];
    if passed_on("GRADLE_RO_DEP_CACHE").is_none() && theirs.join("caches/modules-2").is_dir() {
        all.push(("GRADLE_RO_DEP_CACHE".into(), theirs.join("caches").into()));
    }
    // A daemon outlives its command, and works for the next one with the walls of the first.
    let mut options = passed_on("GRADLE_OPTS").unwrap_or_default();
    if !options.is_empty() {
        options.push(" ");
    }
    options.push("-Dorg.gradle.daemon=false");
    all.push(("GRADLE_OPTS".into(), options));
    all
}

/// What Gradle looks for in its folder besides packages.
const SETTINGS: &[&str] = &["gradle.properties", "init.d", "init.gradle", "init.gradle.kts", "jdks"];

/// `gradlew` locks a file beside each Gradle it has fetched. So the folders are ours, and what is in
/// them leads to the person's.
fn link(own: &Path, theirs: &Path, stand_ins: &[StandIn], look: bool) -> io::Result<()> {
    let gradle = Folder::open(own)?.enter("gradle".as_ref())?;
    for name in SETTINGS {
        let place = theirs.join(name);
        if let Some(stand_in) = stand_ins.iter().find(|own| own.place == real(&place)) {
            gradle.write(name.as_ref(), &stand_in.text)?;
        } else if place.exists() {
            gradle.link(&place, name.as_ref())?;
        }
    }
    let theirs = theirs.join("wrapper/dists");
    if !look || !theirs.is_dir() {
        return Ok(());
    }
    let versions = gradle.enter("wrapper".as_ref())?.enter("dists".as_ref())?;
    for version in std::fs::read_dir(theirs)?.flatten() {
        for download in std::fs::read_dir(version.path()).into_iter().flatten().flatten() {
            let files: Vec<_> = std::fs::read_dir(download.path()).into_iter().flatten().flatten().collect();
            let ends = |name: &OsStr, end: &str| name.as_bytes().ends_with(end.as_bytes());
            if !files.iter().any(|file| ends(&file.file_name(), ".ok")) {
                continue;
            }
            let folder = versions.enter(&version.file_name())?.enter(&download.file_name())?;
            for file in files.iter().filter(|file| !ends(&file.file_name(), ".lck")) {
                folder.link(&file.path(), &file.file_name())?;
            }
        }
    }
    Ok(())
}

/// A folder where commands can write. One of them could put a link in the place of a folder, to
/// have us write elsewhere. So each step starts from the one before, and follows no link.
struct Folder(File);

impl Folder {
    const WAY: libc::c_int = libc::O_DIRECTORY | libc::O_NOFOLLOW;

    fn open(path: &Path) -> io::Result<Self> {
        File::options().read(true).custom_flags(Self::WAY).open(path).map(Self)
    }

    /// Makes it when it isn't there.
    fn enter(&self, name: &OsStr) -> io::Result<Self> {
        let name = CString::new(name.as_bytes())?;
        let here = self.0.as_raw_fd();
        // SAFETY: the name outlives both calls, and the new number is ours alone.
        unsafe {
            is_there(check(libc::mkdirat(here, name.as_ptr(), 0o700)))?;
            let way = libc::O_RDONLY | libc::O_CLOEXEC | Self::WAY;
            let folder = libc::openat(here, name.as_ptr(), way);
            check(folder)?;
            Ok(Self(File::from_raw_fd(folder)))
        }
    }

    fn link(&self, to: &Path, name: &OsStr) -> io::Result<()> {
        let (to, name) = (CString::new(to.as_os_str().as_bytes())?, CString::new(name.as_bytes())?);
        let here = self.0.as_raw_fd();
        // SAFETY: both texts outlive the calls, and no more is written than there is room for.
        unsafe {
            if check(libc::symlinkat(to.as_ptr(), here, name.as_ptr())).is_ok() {
                return Ok(());
            }
            let mut now = [0_u8; 1024];
            let length = libc::readlinkat(here, name.as_ptr(), now.as_mut_ptr().cast(), now.len());
            if usize::try_from(length).is_ok_and(|length| &now[..length] == to.as_bytes()) {
                return Ok(());
            }
            // A copy from when the original was closed, or what a command has put there.
            libc::unlinkat(here, name.as_ptr(), 0);
            is_there(check(libc::symlinkat(to.as_ptr(), here, name.as_ptr())))
        }
    }

    /// Puts a file there, whatever there was. Another command may read it at the same moment, so it
    /// is there as a whole or not at all.
    fn write(&self, name: &OsStr, text: &[u8]) -> io::Result<()> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = CString::new(name.as_bytes())?;
        if self.read(&name).is_ok_and(|now| now == text) {
            return Ok(());
        }
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let draft = CString::new(format!(".{}-{count}", std::process::id()))?;
        let here = self.0.as_raw_fd();
        let way = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: the names outlive the calls, and the new number is ours alone.
        let mut file = unsafe {
            // Left by a run that was killed.
            libc::unlinkat(here, draft.as_ptr(), 0);
            let file = libc::openat(here, draft.as_ptr(), way, 0o600);
            check(file)?;
            File::from_raw_fd(file)
        };
        let done = file.write_all(text).and_then(|()| {
            // SAFETY: the same.
            check(unsafe { libc::renameat(here, draft.as_ptr(), here, name.as_ptr()) })
        });
        if done.is_err() {
            // SAFETY: the same.
            unsafe { libc::unlinkat(here, draft.as_ptr(), 0) };
        }
        done
    }

    /// Only a file. Something else could keep us waiting for ever.
    fn read(&self, name: &CStr) -> io::Result<Vec<u8>> {
        let way = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
        // SAFETY: the name outlives the call, and the new number is ours alone.
        let file = unsafe {
            let file = libc::openat(self.0.as_raw_fd(), name.as_ptr(), way);
            check(file)?;
            File::from_raw_fd(file)
        };
        if !file.metadata()?.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut text = Vec::new();
        file.take(1 << 21).read_to_end(&mut text)?;
        Ok(text)
    }
}

fn is_there(made: io::Result<()>) -> io::Result<()> {
    match made {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home with a Gradle that is whole, one that isn't, and settings.
    fn ground() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        for file in [
            "home/wrapper/dists/gradle-8-bin/abc/gradle-8-bin.zip.ok",
            "home/wrapper/dists/gradle-8-bin/abc/gradle-8-bin.zip.lck",
            "home/wrapper/dists/gradle-8-bin/abc/gradle-8/bin/gradle",
            "home/wrapper/dists/gradle-9-bin/def/gradle-9-bin.zip.part",
            "home/init.d/mirror.gradle",
            "home/caches/modules-2/x",
        ] {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "theirs").unwrap();
        }
        std::fs::create_dir(root.join("own")).unwrap();
        let (own, home) = (root.join("own"), root.join("home"));
        (folder, own, home)
    }

    #[test]
    fn gradle_finds_what_the_person_has() {
        let (_folder, own, home) = ground();
        for _ in 0..2 {
            let all = gradle_variables(&own, &home, &[], true);
            let of = |name: &str| all.iter().find(|(own, _)| own == name).map(|(_, value)| value.clone());
            assert_eq!(of("GRADLE_USER_HOME"), Some(own.join("gradle").into()));
            assert_eq!(of("GRADLE_RO_DEP_CACHE"), Some(home.join("caches").into()));
            assert!(of("GRADLE_OPTS").unwrap().to_str().unwrap().ends_with("-Dorg.gradle.daemon=false"));
        }
        let ours = own.join("gradle");
        let read = |name: &str| std::fs::read_to_string(ours.join(name)).ok();
        assert_eq!(read("init.d/mirror.gradle").as_deref(), Some("theirs"));
        let version = "wrapper/dists/gradle-8-bin/abc";
        assert_eq!(read(&format!("{version}/gradle-8/bin/gradle")).as_deref(), Some("theirs"));
        assert!(ours.join(version).join("gradle-8-bin.zip.ok").exists());
        // The lock has to be ours, or it can't be taken. What is only half there is fetched anew.
        assert!(ours.join(version).join("gradle-8-bin.zip.lck").symlink_metadata().is_err());
        assert!(!ours.join("wrapper/dists/gradle-9-bin").exists());
    }

    /// A command can write there, and we aren't in the sandbox.
    #[test]
    fn a_link_in_the_cache_leads_us_nowhere() {
        for place in ["gradle", "gradle/wrapper", "gradle/wrapper/dists", "gradle/wrapper/dists/gradle-8-bin"]
        {
            let (folder, own, home) = ground();
            let elsewhere = folder.path().join("elsewhere");
            std::fs::create_dir(&elsewhere).unwrap();
            let place = own.join(place);
            std::fs::create_dir_all(place.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &place).unwrap();
            gradle_variables(&own, &home, &[], true);
            assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0, "{}", place.display());
        }
    }

    #[test]
    fn java_is_told_only_where_it_is_at_home() {
        let folder = tempfile::tempdir().unwrap();
        let inner = folder.path().join("server");
        std::fs::create_dir(&inner).unwrap();
        let folders = [folder.path(), &inner];
        assert!(!is_at_home(&folders, "npm test"));
        assert!(is_at_home(&folders, "cd android && ./gradlew test"));
        std::fs::write(inner.join("pom.xml"), "").unwrap();
        assert!(is_at_home(&folders, "make test"));
    }

    #[test]
    fn maven_reads_two_repositories_unless_somebody_moved_it() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let (project, own, home) = (root.join("p"), root.join("own"), root.join("h"));
        let nothing: [OsString; 0] = [];
        assert_eq!(maven(&project, &own, &home), nothing, "without a repository there is nothing to read");
        std::fs::create_dir_all(home.join(".m2/repository")).unwrap();
        std::fs::create_dir_all(project.join(".mvn")).unwrap();
        let (ours, theirs) = (own.join("maven"), home.join(".m2/repository"));
        let both = [
            format!("-Dmaven.repo.local={}", ours.display()),
            format!("-Dmaven.repo.local.tail={}", theirs.display()),
        ];
        assert_eq!(maven(&project, &own, &home), both.map(OsString::from));
        for (file, text) in [
            (project.join(".mvn/maven.config"), "-Dmaven.repo.local=repo\n"),
            (home.join(".m2/settings.xml"), "<settings><localRepository>/r</localRepository></settings>"),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(maven(&project, &own, &home), nothing, "{text}");
            std::fs::write(&file, "").unwrap();
        }
        assert_eq!(maven(&project, &root.join("with space"), &home), nothing);
    }

    fn stand_in(place: &Path) -> [StandIn; 1] {
        [StandIn { place: real(place), text: b"[hidden]"[..].into() }]
    }

    #[test]
    fn maven_is_told_of_our_copy_unless_other_settings_are_named() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let (project, own, home) = (root.join("p"), root.join("own"), root.join("h"));
        for folder in [&project.join(".mvn"), &own, &home.join(".m2")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let stand_ins = stand_in(&home.join(".m2/settings.xml"));
        let told = |command: &str| maven_settings(&project, &own, &home, command, &stand_ins);
        let copy = own.join("maven-settings.xml");
        let ours = Some(OsString::from(format!("-s {}", copy.display())));
        for command in ["mvn test", "curl -s localhost && ./mvnw test", "make"] {
            assert_eq!(told(command), ours, "{command}");
        }
        assert_eq!(std::fs::read(&copy).unwrap(), b"[hidden]");
        for command in ["mvn -s ci.xml test", "cd x; ./mvnw test --settings=ci.xml"] {
            assert_eq!(told(command), None, "{command}");
        }
        std::fs::write(project.join(".mvn/maven.config"), "-s\nci.xml\n").unwrap();
        assert_eq!(told("mvn test"), None);
        assert_eq!(
            maven_settings(&project, &own, &home, "mvn test", &[]),
            None,
            "there is none, or it is open"
        );
    }

    /// A copy takes the place of a link, and goes when the person opens the original.
    #[test]
    fn gradle_gets_a_copy_of_its_settings_and_never_writes_through_a_link() {
        let (folder, own, home) = ground();
        let place = home.join("gradle.properties");
        std::fs::write(&place, "theirs").unwrap();
        let ours = own.join("gradle/gradle.properties");
        let elsewhere = folder.path().join("elsewhere");
        std::fs::write(&elsewhere, "untouched").unwrap();
        gradle_variables(&own, &home, &[], false);
        assert_eq!(std::fs::read_link(&ours).unwrap(), place);
        for _ in 0..2 {
            gradle_variables(&own, &home, &stand_in(&place), false);
            assert_eq!(std::fs::read(&ours).unwrap(), b"[hidden]");
            std::fs::remove_file(&ours).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &ours).unwrap();
        }
        gradle_variables(&own, &home, &[], false);
        assert_eq!(std::fs::read_link(&ours).unwrap(), place);
        assert_eq!(std::fs::read(&place).unwrap(), b"theirs");
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"untouched");
        assert!(
            !std::fs::read_dir(own.join("gradle"))
                .unwrap()
                .any(|file| { file.unwrap().file_name().to_string_lossy().starts_with(".") })
        );
    }
}
