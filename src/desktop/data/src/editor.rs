//! The editor a draft opens in, and the draft file it opens on — the
//! desktop's port of the TUI's `model/externalEditor.ts`.
//!
//! The split of `"code --wait"` into a program and its leading arguments is
//! quote-aware, so a Windows install such as
//! `"C:\Program Files\Microsoft VS Code\Code.exe" --wait` survives, and the
//! draft file is always appended as its own argument. Nothing here builds a
//! shell command by joining strings: an editor is a program and arguments, as
//! the platform's own spawn takes them.

use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// A program and the arguments it starts with; the draft file goes last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorCommand {
    pub command: String,
    pub args: Vec<String>,
}

impl EditorCommand {
    /// The whole command line as one list, the draft file last: what a spawn
    /// takes, never a joined string.
    pub fn with_file(&self, file: &Path) -> Vec<String> {
        let mut argv = vec![self.command.clone()];
        argv.extend(self.args.iter().cloned());
        argv.push(file.to_string_lossy().into_owned());
        argv
    }
}

/// Splits `"code --wait"` into a program and its leading arguments. Quoted
/// segments stay whole; an empty line falls back to `vi`, as the TUI does.
pub fn parse_editor_command(raw: &str) -> EditorCommand {
    let mut parts: Vec<String> = vec![];
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for ch in raw.trim().chars() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                started = true;
            }
            None if ch.is_whitespace() => {
                if started || !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => current.push(ch),
        }
    }
    if started || !current.is_empty() {
        parts.push(current);
    }
    parts.retain(|part| !part.is_empty());
    let mut parts = parts.into_iter();
    EditorCommand {
        command: parts.next().unwrap_or_else(|| "vi".into()),
        args: parts.collect(),
    }
}

/// The order an editor is looked for in when the person has not named one:
/// graphical ones on macOS, Notepad on Windows, and plain `vi` elsewhere, as
/// the TUI leaves Linux to whatever the person has.
pub fn default_editor_candidates(platform: &str) -> &'static [&'static str] {
    match platform {
        "macos" => &["code --wait", "zed --wait", "open -W -e"],
        "windows" => &["notepad"],
        _ => &["vi"],
    }
}

/// The editor to use: `$VISUAL`, then `$EDITOR`, then the platform's own
/// default. An explicit choice is taken as it stands, even a bare `vim`.
pub fn resolve_editor_command(
    visual: Option<&str>,
    editor: Option<&str>,
    platform: &str,
) -> EditorCommand {
    let named = visual
        .filter(|value| !value.trim().is_empty())
        .or_else(|| editor.filter(|value| !value.trim().is_empty()));
    if let Some(named) = named {
        return parse_editor_command(named);
    }
    let candidates = default_editor_candidates(platform);
    candidates.last().map_or_else(
        || parse_editor_command("vi"),
        |last| parse_editor_command(last),
    )
}

/// The editor to use, checking the platform's defaults for one that is
/// installed: the first found on `PATH` wins, with the last kept as the
/// unchecked fallback.
pub fn preferred_editor_command(
    visual: Option<&str>,
    editor: Option<&str>,
    platform: &str,
    exists: impl Fn(&str) -> bool,
) -> EditorCommand {
    let named = visual
        .filter(|value| !value.trim().is_empty())
        .or_else(|| editor.filter(|value| !value.trim().is_empty()));
    if let Some(named) = named {
        return parse_editor_command(named);
    }
    let candidates = default_editor_candidates(platform);
    for candidate in candidates {
        let parsed = parse_editor_command(candidate);
        if exists(&parsed.command) {
            return parsed;
        }
    }
    candidates.last().map_or_else(
        || parse_editor_command("vi"),
        |last| parse_editor_command(last),
    )
}

/// The environment the editor is resolved from, so the call site names the
/// variables once.
pub fn editor_from_env() -> EditorCommand {
    preferred_editor_command(
        std::env::var("VISUAL").ok().as_deref(),
        std::env::var("EDITOR").ok().as_deref(),
        std::env::consts::OS,
        on_path,
    )
}

/// Whether a program is on `PATH`, without running it: the same look a shell
/// does, and no shell.
pub fn on_path(command: &str) -> bool {
    let path = Path::new(command);
    if path.is_absolute() || command.contains(std::path::MAIN_SEPARATOR) {
        return path.is_file();
    }
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        // Windows installs editors as shims: `code` is `code.cmd`, or an
        // `code.exe` for the ones that ship a binary.
        [None, Some("cmd"), Some("exe")].iter().any(|suffix| {
            let name = match suffix {
                Some(suffix) => format!("{command}.{suffix}"),
                None => command.to_string(),
            };
            executable(&dir.join(name))
        })
    })
}

/// A file that can be run: a file, and on Unix one with an execute bit.
fn executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// A draft on disk, for the editor to open on: its own directory, so reading
/// back what the person wrote touches nothing else and cleaning up removes
/// exactly this file.
#[derive(Debug)]
pub struct Draft {
    dir: PathBuf,
    file: PathBuf,
}

/// Creates the draft's directory readable by its owner only (the TUI's
/// `mkdtemp` does the same): a draft can carry pasted secrets.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(dir)
    }
}

/// Writes the draft file readable by its owner only.
fn write_private_file(file: &Path, text: &str) -> io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(file)?.write_all(text.as_bytes())
}

impl Draft {
    /// Writes `text` to a fresh draft file under the system's temporary
    /// directory.
    pub fn write(text: &str) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let dir = loop {
            let at = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("moxen-draft-{}-{at}-{nanos}", std::process::id()));
            match create_private_dir(&dir) {
                Ok(()) => break dir,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        };
        let file = dir.join("draft.md");
        write_private_file(&file, text)?;
        Ok(Self { dir, file })
    }

    /// The file the editor is pointed at.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// What the draft says now, after the editor closed.
    pub fn read(&self) -> io::Result<String> {
        std::fs::read_to_string(&self.file)
    }

    /// Whether the person changed anything; an editor that never wrote reads
    /// back the text that went in.
    pub fn changed(&self, before: &str) -> io::Result<bool> {
        Ok(self.read()? != before)
    }

    /// Removes the draft and its directory, saying nothing when it is already
    /// gone: a cleanup is never the thing that fails a turn.
    pub fn clean(self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_draft_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let draft = Draft::write("a pasted secret").unwrap();
        let dir = draft.file().parent().unwrap();
        let dir_mode = std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(draft.file())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
        draft.clean();
    }

    #[test]
    fn a_command_line_splits_into_a_program_and_its_arguments() {
        assert_eq!(
            parse_editor_command("code --wait"),
            EditorCommand {
                command: "code".into(),
                args: vec!["--wait".into()]
            }
        );
        assert_eq!(
            parse_editor_command("  "),
            EditorCommand {
                command: "vi".into(),
                args: vec![]
            }
        );
    }

    /// A Windows install with a space in its path survives the split, and the
    /// draft file goes last without being quoted by hand.
    #[test]
    fn a_quoted_path_stays_one_argument() {
        let parsed =
            parse_editor_command(r#""C:\Program Files\Microsoft VS Code\Code.exe" --wait"#);
        assert_eq!(
            parsed.command,
            r"C:\Program Files\Microsoft VS Code\Code.exe"
        );
        assert_eq!(parsed.args, vec!["--wait".to_string()]);
        let argv = parsed.with_file(Path::new(r"C:\Temp\moxen-draft\draft.md"));
        assert_eq!(
            argv,
            vec![
                r"C:\Program Files\Microsoft VS Code\Code.exe".to_string(),
                "--wait".to_string(),
                r"C:\Temp\moxen-draft\draft.md".to_string(),
            ]
        );
    }

    #[test]
    fn an_explicit_editor_wins_over_the_platform_default() {
        let named = resolve_editor_command(Some("nvim"), Some("vim"), "macos");
        assert_eq!(named.command, "nvim");
        // `$EDITOR` alone is still an explicit choice.
        assert_eq!(
            resolve_editor_command(None, Some("ed -s"), "macos"),
            EditorCommand {
                command: "ed".into(),
                args: vec!["-s".into()]
            }
        );
        // Nothing named on macOS: the cascade still ends at a text editor.
        assert_eq!(
            resolve_editor_command(None, None, "macos").command,
            "open",
            "the last macOS candidate is the one kept as the fallback"
        );
        assert_eq!(resolve_editor_command(None, None, "linux").command, "vi");
        assert_eq!(
            resolve_editor_command(None, None, "windows").command,
            "notepad"
        );
    }

    #[test]
    fn an_installation_is_looked_for_before_the_fallback_is_taken() {
        assert_eq!(default_editor_candidates("macos")[0], "code --wait");
        // VS Code is not installed, Zed is: Zed is chosen, not the fallback.
        let found = preferred_editor_command(None, None, "macos", |command| command == "zed");
        assert_eq!(found.command, "zed");
        assert_eq!(found.args, vec!["--wait".to_string()]);
        // Nothing installed: the last candidate is used unchecked.
        let none = preferred_editor_command(None, None, "macos", |_| false);
        assert_eq!(none.command, "open");
        assert_eq!(none.args, vec!["-W".to_string(), "-e".to_string()]);
        // An explicit choice is never second-guessed.
        let named = preferred_editor_command(Some("vim"), None, "macos", |_| false);
        assert_eq!(named.command, "vim");
    }

    #[test]
    fn a_draft_is_its_own_file_and_reads_back_what_was_written() {
        let draft = Draft::write("half a question").expect("a draft");
        assert!(draft.file().is_file());
        assert_eq!(draft.file().file_name().unwrap(), "draft.md");
        assert_eq!(draft.read().expect("its text"), "half a question");
        assert!(!draft.changed("half a question").expect("a comparison"));
        std::fs::write(draft.file(), "a whole question").expect("written");
        assert!(draft.changed("half a question").expect("a comparison"));
        let path = draft.file().to_path_buf();
        draft.clean();
        assert!(!path.exists(), "the draft is gone with its directory");
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn two_drafts_never_share_a_directory() {
        let one = Draft::write("one").expect("a draft");
        let two = Draft::write("two").expect("a draft");
        assert_ne!(one.file(), two.file());
        one.clean();
        two.clean();
    }

    #[test]
    fn a_program_on_the_path_is_found_without_running_it() {
        // The test process is itself a program on disk, at an absolute path.
        let itself = std::env::current_exe().expect("a test binary");
        assert!(on_path(&itself.to_string_lossy()));
        assert!(!on_path("moxen-a-program-that-is-not-installed-anywhere"));
    }
}
