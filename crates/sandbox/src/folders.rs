//! The folders the sandbox gives to commands: a temporary one, and one for caches.

use std::{
    ffi::OsString,
    hash::{BuildHasher, Hasher, RandomState},
    io,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt},
    },
    path::{Path, PathBuf},
};

use crate::environment::Variables;

/// Caches that tools must be able to write to, or they don't start or complain each time.
const CACHES: &[(&str, &str)] = &[
    ("GOCACHE", "go-build"),
    ("GOMODCACHE", "go-mod"),
    ("PIP_CACHE_DIR", "pip"),
    ("UV_CACHE_DIR", "uv"),
    ("npm_config_cache", "npm"),
];

/// The temporary folder of one session. It goes when the session ends.
#[derive(Debug)]
pub struct Temporary {
    /// Holds those of all sessions, and none of them can look into another.
    pub shared: PathBuf,
    pub own: PathBuf,
    /// The same folder by the name programs get.
    pub short: PathBuf,
    pub keep: std::sync::atomic::AtomicBool,
}

impl Temporary {
    pub fn new() -> io::Result<Self> {
        // Short, because the path of a Unix socket below it has to fit in 104 bytes. The
        // temporary folder macOS gives a person is too long for that already.
        let base = if cfg!(target_os = "macos") { PathBuf::from("/tmp") } else { std::env::temp_dir() };
        // SAFETY: only reads a number.
        let me = unsafe { libc::getuid() };
        let (all, one) = (format!("blinkcode-{me}"), RandomState::new().build_hasher().finish() as u32);
        let shared = base.canonicalize()?.join(&all);
        private_folder(&shared, me)?;
        let one = format!("{one:08x}");
        let own = shared.join(&one);
        std::fs::DirBuilder::new().mode(0o700).create(&own)?;
        #[cfg(target_os = "macos")]
        {
            // Where the tools of Xcode are. Without it the first `cc` or `git` of a session looks
            // for seconds and says so. It may be missing, and is then made in our folder.
            let name = "xcrun_db";
            let _ = std::fs::copy(std::env::temp_dir().join(name), own.join(name));
        }
        Ok(Self { shared, own, short: base.join(all).join(one), keep: false.into() })
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.keep.load(std::sync::atomic::Ordering::Relaxed) {
            // What can't be removed now, the system removes with the rest of its temporary files.
            let _ = std::fs::remove_dir_all(&self.own);
        }
    }
}

/// Anyone may make a folder in `/tmp`, so one that is there already must be ours alone.
fn private_folder(folder: &Path, me: u32) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(folder) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let about = folder.symlink_metadata()?;
    if about.is_dir() && about.uid() == me && about.mode() & 0o077 == 0 {
        return Ok(());
    }
    let why = format!("{} belongs to somebody else, or others can open it", folder.display());
    Err(io::Error::new(io::ErrorKind::PermissionDenied, why))
}

/// The folder in which the sandboxes note what they put into whose project, beside the temporary
/// folders of most sessions. It is the same for every session of a person, whatever `HOME` and
/// the variables that move our folders say: two sessions in one project have to know of each
/// other, or one takes away what the other needs.
///
/// It is closed to the commands of every session. So whatever of ours has to lie among temporary files
/// belongs in here.
pub fn shared() -> io::Result<PathBuf> {
    // SAFETY: only reads a number.
    let me = unsafe { libc::getuid() };
    let shared = Path::new("/tmp").canonicalize()?.join(format!("blinkcode-{me}"));
    private_folder(&shared, me)?;
    Ok(shared)
}

/// Where we keep files that can be made again. `BLINKCODE_HOME` moves everything of ours.
pub fn cache() -> PathBuf {
    let own = std::env::var_os("BLINKCODE_HOME").map(PathBuf::from).filter(|own| own.is_absolute());
    if let Some(own) = own {
        return own.join("data").join("cache");
    }
    let system = || {
        let home = crate::private::home()?;
        Some(home.join(if cfg!(target_os = "macos") { "Library/Caches" } else { ".cache" }))
    };
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(system)
        .unwrap_or_else(std::env::temp_dir)
        .join("blinkcode")
}

/// The caches of commands in the sandbox. Each project has its own and nothing outside the
/// sandbox uses them, so what a command leaves there can't reach another project or the person.
pub fn caches(project: &Path) -> io::Result<(PathBuf, Variables)> {
    let (folder, mut variables) =
        caches_in(&cache().join("sandbox").join(format!("{:016x}", number(project))))?;
    variables.extend(crate::java::variables(project, &folder));
    Ok((folder, variables))
}

pub fn caches_in(folder: &Path) -> io::Result<(PathBuf, Variables)> {
    std::fs::create_dir_all(folder)?;
    let folder = folder.canonicalize()?;
    let own = CACHES.iter().map(|(name, below)| ((*name).into(), folder.join(below).into_os_string()));
    let variables = own.chain(go(&folder)).collect();
    Ok((folder, variables))
}

/// Go keeps more beside its caches. It gets a folder of its own for that in front of the
/// person's, and takes the modules they have already as from a server, so it checks them as such.
fn go(own: &Path) -> [(OsString, OsString); 2] {
    let variable = crate::environment::passed_on;
    let theirs = variable("GOPATH").or_else(|| Some(crate::private::home()?.join("go").into()));
    let theirs = theirs.unwrap_or_default();
    let modules = variable("GOMODCACHE").map(PathBuf::from).or_else(|| {
        Some(std::env::split_paths(&theirs).find(|folder| folder.is_absolute())?.join("pkg/mod"))
    });
    let mut proxy = OsString::new();
    if let Some(modules) = modules {
        proxy.push("file://");
        proxy.push(modules.join("cache/download"));
        proxy.push(",");
    }
    // When theirs has a password in it, the public one is no stand-in: it would be asked for the
    // names of their own modules.
    let usual = if std::env::var_os("GOPROXY").is_some_and(|value| !value.is_empty()) {
        "off"
    } else {
        "https://proxy.golang.org,direct"
    };
    proxy.push(variable("GOPROXY").unwrap_or_else(|| usual.into()));
    let mut path = own.join("go").into_os_string();
    if !theirs.is_empty() {
        path.push(":");
        path.push(theirs);
    }
    [("GOPATH".into(), path), ("GOPROXY".into(), proxy)]
}

/// The same for the same path in every version of the program, since two may run side by side.
/// This is FNV-1a.
pub fn number(path: &Path) -> u64 {
    path.as_os_str()
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |sum, byte| (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alone in its process, so it may set variables.
    #[test]
    fn go_gets_no_password_and_asks_nobody_else() {
        let proxy = |value: &str| {
            // SAFETY: nothing else runs in this process.
            unsafe { std::env::set_var("GOPROXY", value) };
            go(Path::new("/own"))[1].1.clone().into_string().unwrap()
        };
        assert!(proxy("").ends_with(",https://proxy.golang.org,direct"));
        assert!(proxy("https://go.example.com").ends_with(",https://go.example.com"));
        let without = proxy("https://user:token0123@go.example.com,direct");
        assert!(without.ends_with(",off") && !without.contains("token0123"), "{without}");
    }
}
