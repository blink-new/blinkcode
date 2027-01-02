//! Gradle and Maven in the sandbox. Both can read what the person has already, and put what is new
//! into the cache of the project.

use std::{
    collections::BTreeSet,
    ffi::{CString, OsStr, OsString},
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::Mutex,
};

use blinkcode_api::CommandRequest;
use blinkcode_protocol::within_reach;

use crate::{environment::passed_on, spawn::check};

/// `own` is the cache of this project, where its commands can write.
pub fn variables(project: &Path, own: &Path, request: &CommandRequest) -> Vec<(OsString, OsString)> {
    let Some(home) = crate::private::home() else { return Vec::new() };
    let mut all = Vec::new();
    all.extend(maven(project, own, &home));
    let gradle = passed_on("GRADLE_USER_HOME").map_or_else(|| home.join(".gradle"), Into::into);
    if gradle.is_dir() {
        // Looking through all versions takes a while. So a new one is there for a command that says
        // Gradle, or in the next session.
        static SEEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
        let is_new = SEEN.lock().is_ok_and(|mut seen| seen.insert(own.to_owned()));
        all.extend(gradle_variables(own, &gradle, is_new || request.command.contains("gradle")));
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
        || folders.iter().any(|folder| {
            SIGNS.iter().any(|sign| within_reach(folder.join(sign)).is_some_and(|file| file.exists()))
        })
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
fn maven(project: &Path, own: &Path, home: &Path) -> Option<(OsString, OsString)> {
    const PLACE: &str = "maven.repo.local";
    let theirs = home.join(".m2/repository");
    let says = |file: &Path, what: &str| {
        let text = within_reach(file).and_then(|file| std::fs::read_to_string(file).ok());
        text.is_some_and(|text| text.contains(what))
    };
    let own_args = passed_on("MAVEN_ARGS").unwrap_or_default();
    let is_moved = own_args.to_string_lossy().contains(PLACE)
        || passed_on("MAVEN_OPTS").is_some_and(|options| options.to_string_lossy().contains(PLACE))
        || says(&home.join(".m2/settings.xml"), "<localRepository>")
        || says(&project.join(".mvn/maven.config"), PLACE);
    // Its script cuts the arguments at each space.
    let has_space = |path: &Path| path.as_os_str().as_bytes().iter().any(u8::is_ascii_whitespace);
    if is_moved || !theirs.is_dir() || has_space(own) || has_space(&theirs) {
        return None;
    }
    let mut args = own_args;
    for (name, place) in [(PLACE, own.join("maven")), ("maven.repo.local.tail", theirs)] {
        if !args.is_empty() {
            args.push(" ");
        }
        args.push(format!("-D{name}="));
        args.push(place);
    }
    Some(("MAVEN_ARGS".into(), args))
}

fn gradle_variables(own: &Path, theirs: &Path, look: bool) -> Vec<(OsString, OsString)> {
    // Without them the settings of the person don't count, and `gradlew` fetches Gradle anew.
    if look {
        let _ = link(own, theirs);
    }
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
fn link(own: &Path, theirs: &Path) -> io::Result<()> {
    let gradle = Folder::open(own)?.enter("gradle".as_ref())?;
    for name in SETTINGS {
        if theirs.join(name).exists() {
            gradle.link(&theirs.join(name), name.as_ref())?;
        }
    }
    let theirs = theirs.join("wrapper/dists");
    if !theirs.is_dir() {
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
        // SAFETY: both texts outlive the call.
        is_there(check(unsafe { libc::symlinkat(to.as_ptr(), self.0.as_raw_fd(), name.as_ptr()) }))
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
            let all = gradle_variables(&own, &home, true);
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
            gradle_variables(&own, &home, true);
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
        assert_eq!(maven(&project, &own, &home), None, "without a repository there is nothing to read");
        std::fs::create_dir_all(home.join(".m2/repository")).unwrap();
        std::fs::create_dir_all(project.join(".mvn")).unwrap();
        let (name, value) = maven(&project, &own, &home).unwrap();
        let (ours, theirs) = (own.join("maven"), home.join(".m2/repository"));
        let both =
            format!("-Dmaven.repo.local={} -Dmaven.repo.local.tail={}", ours.display(), theirs.display());
        assert_eq!((name.to_str().unwrap(), value.to_str().unwrap()), ("MAVEN_ARGS", &*both));
        for (file, text) in [
            (project.join(".mvn/maven.config"), "-Dmaven.repo.local=repo\n"),
            (home.join(".m2/settings.xml"), "<settings><localRepository>/r</localRepository></settings>"),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(maven(&project, &own, &home), None, "{text}");
            std::fs::write(&file, "").unwrap();
        }
        assert_eq!(maven(&project, &root.join("with space"), &home), None);
    }
}
