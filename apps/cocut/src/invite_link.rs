//! `cocut://` invite links: opening one starts CoCut and joins the session.

/// Take the invite link out of the command line's files, if there is one.
pub fn take(files: &mut Vec<String>) -> Option<String> {
    let at = files.iter().position(|f| f.starts_with("cocut://"))?;
    Some(files.remove(at))
}

/// Tell Windows that this program opens `cocut://` links. Per user, no administrator rights;
/// done at every start so the entry follows the program if it moves.
pub fn register() {
    #[cfg(windows)]
    std::thread::spawn(|| {
        use std::os::windows::process::CommandExt as _;
        const NO_WINDOW: u32 = 0x0800_0000;
        let Ok(exe) = std::env::current_exe() else { return };
        let open = format!("\"{}\" \"%1\"", exe.display());
        const KEY: &str = r"HKCU\Software\Classes\cocut";
        let command = format!(r"{KEY}\shell\open\command");
        let entries: [&[&str]; 3] = [
            &[KEY, "/ve", "/d", "URL:CoCut invite"],
            &[KEY, "/v", "URL Protocol", "/d", ""],
            &[&command, "/ve", "/d", &open],
        ];
        for entry in entries {
            let done = std::process::Command::new("reg").arg("add").args(entry).arg("/f").creation_flags(NO_WINDOW).output();
            if !done.is_ok_and(|o| o.status.success()) {
                log::warn!("could not register cocut:// links");
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_link_is_taken_out_of_the_files() {
        let mut files = vec!["a.mp4".to_string(), "cocut://p2p/abc/def".to_string()];
        assert_eq!(super::take(&mut files).as_deref(), Some("cocut://p2p/abc/def"));
        assert_eq!(files, ["a.mp4"]);
        assert_eq!(super::take(&mut files), None);
    }
}
