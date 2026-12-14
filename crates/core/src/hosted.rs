//! Apps that run inside another program, and helpers that belong to one
//! (docs/adr/0007-app-categorization.md, part 1).
//!
//! * **Generic hosts.** `javaw.exe` and `python.exe` run many different
//!   apps, so their file name says nothing. The app is the jar or script
//!   on the command line, or for Minecraft (and launchers built on it) the
//!   game folder passed as `--gameDir`. [`hosted_target`] finds it.
//! * **Helpers.** Some launchers draw their windows from a helper process
//!   (`steamwebhelper.exe`); [`folds_into_parent`] says the time belongs to
//!   the process that started it.
//!
//! The platform crates read the command line and parent process; the
//! decisions live here so the tracker and the Close lookup always agree.

/// Hosts whose own name says nothing about the app they run.
const HOSTS: &[&str] = &["java.exe", "javaw.exe", "python.exe", "pythonw.exe"];

/// Helper processes whose windows belong to the program that started them.
const HELPERS: &[&str] = &["steamwebhelper.exe", "epicwebhelper.exe"];

/// File name of the folder `--gameDir` points at, joined to make the key.
/// Minecraft has no executable of its own, so this stands in for one.
pub const GAME_DIR_MARKER: &str = "game";

/// Whether `basename` (lower case) is a generic host such as `javaw.exe`.
pub fn is_host(basename: &str) -> bool {
    HOSTS.contains(&basename)
        || (basename.starts_with("python") && basename.ends_with(".exe") && !basename.contains('-'))
}

/// Whether `basename` (lower case) is a helper whose time belongs to the
/// process that started it.
pub fn folds_into_parent(basename: &str) -> bool {
    HELPERS.contains(&basename)
}

/// Split a Windows command line the way `CommandLineToArgvW` does: spaces
/// separate arguments outside quotes, `\"` is a literal quote, and
/// backslashes are literal unless they precede a quote.
pub fn split_command_line(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut quoted = false;
    let mut backslashes = 0usize;
    for c in line.chars() {
        match c {
            '\\' => {
                backslashes += 1;
                in_arg = true;
            }
            '"' => {
                current.extend(std::iter::repeat_n('\\', backslashes / 2));
                if backslashes % 2 == 1 {
                    current.push('"');
                } else {
                    quoted = !quoted;
                }
                backslashes = 0;
                in_arg = true;
            }
            ' ' | '\t' if !quoted => {
                current.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                if in_arg {
                    args.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            other => {
                current.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                current.push(other);
                in_arg = true;
            }
        }
    }
    current.extend(std::iter::repeat_n('\\', backslashes));
    if in_arg {
        args.push(current);
    }
    args
}

/// The app a generic host is running, as a path to key it by: the
/// `--gameDir` folder (joined with [`GAME_DIR_MARKER`]), the `-jar` file,
/// or the Python script. `None` when the command line names no such file
/// by an absolute path (a module run with `-m`, a relative script), so the
/// host keeps its own key.
pub fn hosted_target(host_basename: &str, command_line: &str) -> Option<String> {
    if !is_host(host_basename) {
        return None;
    }
    let args = split_command_line(command_line);
    // args[0] is the host itself.
    let rest = args.get(1..).unwrap_or_default();
    let target = if host_basename.starts_with("java") {
        java_target(rest)?
    } else {
        python_target(rest)?
    };
    if !is_absolute(&target) {
        return None;
    }
    Some(target.trim_end_matches(['\\', '/']).to_string())
}

/// The game folder (as `<folder>\game`) or the `-jar` file.
fn java_target(args: &[String]) -> Option<String> {
    if let Some(i) = args
        .iter()
        .position(|a| a.eq_ignore_ascii_case("--gameDir"))
    {
        let dir = args.get(i + 1)?.trim_end_matches(['\\', '/']);
        return Some(format!("{dir}\\{GAME_DIR_MARKER}"));
    }
    let i = args.iter().position(|a| a == "-jar")?;
    args.get(i + 1).cloned()
}

/// A name for a hosted app from its target: the game folder's name
/// (".minecraft" → "Minecraft") or the jar or script's file name without
/// its extension ("chat_bot.py" → "Chat_bot").
pub fn display_name(target: &str) -> String {
    let mut parts = target.rsplit(['\\', '/']);
    let last = parts.next().unwrap_or(target);
    let name = if last.eq_ignore_ascii_case(GAME_DIR_MARKER) {
        parts.next().unwrap_or(last).trim_start_matches('.')
    } else {
        last.rsplit_once('.').map_or(last, |(stem, _)| stem)
    };
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => last.to_string(),
    }
}

fn python_target(args: &[String]) -> Option<String> {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        match a.as_str() {
            // A module or inline code: no file to key on.
            "-m" | "-c" => return None,
            // Options that take a value.
            "-W" | "-X" | "--check-hash-based-pycs" => i += 2,
            s if s.starts_with('-') => i += 1,
            script => return Some(script.to_string()),
        }
    }
    None
}

fn is_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
        || path.starts_with("\\\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_split_like_windows() {
        assert_eq!(
            split_command_line(
                r#""C:\Program Files\Java\bin\javaw.exe" -jar "C:\My Apps\tool.jar" x"#
            ),
            vec![
                r"C:\Program Files\Java\bin\javaw.exe",
                "-jar",
                r"C:\My Apps\tool.jar",
                "x"
            ]
        );
        assert_eq!(
            split_command_line(r#"a \"b\" c\\"#),
            vec!["a", "\"b\"", "c\\\\"]
        );
        assert_eq!(split_command_line(r#"a "b\\" c"#), vec!["a", "b\\", "c"]);
        assert_eq!(
            split_command_line("  spaced   out  "),
            vec!["spaced", "out"]
        );
    }

    #[test]
    fn minecraft_is_keyed_by_its_game_folder() {
        let line = r#""C:\Users\kid\AppData\Roaming\.minecraft\runtime\java-runtime-gamma\bin\javaw.exe" -Xmx2G -cp "a.jar;b.jar" net.minecraft.client.main.Main --username kid --version 1.21 --gameDir C:\Users\kid\AppData\Roaming\.minecraft --assetsDir x"#;
        assert_eq!(
            hosted_target("javaw.exe", line).as_deref(),
            Some(r"C:\Users\kid\AppData\Roaming\.minecraft\game")
        );
    }

    #[test]
    fn jars_and_scripts_are_their_own_apps() {
        assert_eq!(
            hosted_target(
                "javaw.exe",
                r#"javaw -Xmx1G -jar "D:\Tools\Ghidra\ghidra.jar""#
            )
            .as_deref(),
            Some(r"D:\Tools\Ghidra\ghidra.jar")
        );
        assert_eq!(
            hosted_target(
                "pythonw.exe",
                r#"pythonw.exe -u C:\bots\chat_bot.py --verbose"#
            )
            .as_deref(),
            Some(r"C:\bots\chat_bot.py")
        );
        assert_eq!(
            hosted_target("python3.12.exe", r#"python3.12.exe -X utf8 C:\x\y.py"#).as_deref(),
            Some(r"C:\x\y.py")
        );
    }

    #[test]
    fn nothing_to_key_on_keeps_the_host_key() {
        assert_eq!(hosted_target("python.exe", "python -m http.server"), None);
        assert_eq!(
            hosted_target("python.exe", "python script.py"),
            None,
            "relative"
        );
        assert_eq!(hosted_target("python.exe", "python"), None, "a bare REPL");
        assert_eq!(hosted_target("javaw.exe", "javaw -cp a.jar Main"), None);
        assert_eq!(
            hosted_target("chrome.exe", r"chrome C:\x.py"),
            None,
            "not a host"
        );
        assert!(!is_host("python-installer.exe"));
    }

    #[test]
    fn hosted_apps_are_named_after_their_folder_or_file() {
        assert_eq!(
            display_name(r"C:\Users\a\AppData\Roaming\.minecraft\game"),
            "Minecraft"
        );
        assert_eq!(display_name(r"D:\Tools\ghidra.jar"), "Ghidra");
        assert_eq!(display_name(r"C:\bots\chat_bot.py"), "Chat_bot");
    }

    #[test]
    fn launcher_helpers_fold_into_their_parent() {
        assert!(folds_into_parent("steamwebhelper.exe"));
        assert!(!folds_into_parent("steam.exe"));
    }
}
