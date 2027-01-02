use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{How, UpdateError, file_error, files, install_method};

/// The program on this computer and what belongs to it alone, for taking it away.
#[derive(Debug, Clone)]
pub struct Installation {
    program: PathBuf,
    folder: PathBuf,
    /// Names in the search path that lead to the program.
    links: Vec<PathBuf>,
}

impl Installation {
    /// `program` and `folder` as in [`Updater::new`](crate::Updater::new). `search` are the
    /// folders of `PATH`: a link that is left there would lead nowhere.
    pub fn find(
        program: impl Into<PathBuf>,
        folder: impl Into<PathBuf>,
        search: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let named: PathBuf = program.into();
        let program = fs::canonicalize(&named).unwrap_or_else(|_| named.clone());
        let name = program.file_name().unwrap_or_default().to_owned();
        let mut links: Vec<PathBuf> =
            search.into_iter().map(|folder| folder.join(&name)).chain([named]).collect();
        links.retain(|link| link.is_symlink() && fs::canonicalize(link).is_ok_and(|real| real == program));
        links.sort();
        links.dedup();
        Self { program, folder: folder.into(), links }
    }

    pub fn how(&self) -> How {
        install_method(&self.program)
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn links(&self) -> &[PathBuf] {
        &self.links
    }

    /// Asks before anything is deleted: is this ours to remove, and can it be removed?
    pub fn check(&self) -> Result<(), UpdateError> {
        match self.how().removal() {
            Some((name, command)) => Err(UpdateError::Managed { name, command }),
            None => files::check_writable(&self.program),
        }
    }

    /// Takes away the kept version, the links and, last of all, the program. While something is
    /// left the program is too, so it can be asked again.
    pub fn remove(&self) -> Result<(), UpdateError> {
        self.check()?;
        {
            let _lock = files::lock(&self.folder)?;
            files::clear_leftovers(&self.program);
        }
        files::once_free(|| fs::remove_dir_all(&self.folder))
            .map_err(|error| file_error(&self.folder, error))?;
        for link in &self.links {
            fs::remove_file(link).map_err(|error| file_error(link, error))?;
        }
        remove_program(&self.program).map_err(|error| file_error(&self.program, error))
    }
}

#[cfg(unix)]
fn remove_program(program: &Path) -> io::Result<()> {
    // It runs on from the open file until it ends.
    fs::remove_file(program)
}

/// Windows deletes no program that runs, and this one does. So it gives up its name at once, and
/// a small command deletes the file as soon as we have ended.
#[cfg(windows)]
fn remove_program(program: &Path) -> io::Result<()> {
    use std::{os::windows::process::CommandExt, process::Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if fs::remove_file(program).is_ok() && !program.exists() {
        return Ok(());
    }
    let gone = program.with_file_name(format!(".blinkcode-old-{}.exe", std::process::id()));
    files::once_free(|| fs::rename(program, &gone))?;
    // The path comes in as a variable: written into the command it could be read as one.
    let command = "/D /C \"for /l %i in (1,1,60) do @if exist \"%BLINKCODE_GONE%\" \
                   (del /f /q \"%BLINKCODE_GONE%\" 2>nul & ping -n 2 127.0.0.1 >nul)\"";
    let mut cmd = std::process::Command::new("cmd");
    cmd.raw_arg(command).env("BLINKCODE_GONE", &gone).current_dir(std::env::temp_dir());
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
    // When it can't start, one file under a name nobody types is left. The program is removed.
    let _ = blinkcode_api::Start::start(&mut cmd);
    Ok(())
}
