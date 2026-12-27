//! Only opt-in project invitations live here. No keys are put inside project files.
use super::net::JoinLink;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[cfg(windows)]
fn protect(data: &mut [u8], encrypt: bool) -> io::Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len().try_into().map_err(|_| io::ErrorKind::InvalidInput)?, pbData: data.as_mut_ptr() };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: input is live for this synchronous call. DPAPI returns an owned
    // LocalAlloc buffer on success. No machine-wide flag or interactive prompts.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(io::Error::last_os_error());
        }
        let value = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(value)
    }
}

#[cfg(not(windows))]
fn protect(_: &mut [u8], _: bool) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Record {
    Host { project: PathBuf, key: [u8; 32] },
    Invite { name: String, link: JoinLink },
}

fn folder() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    Ok(PathBuf::from(base).join("CoCut").join("Connections-v1"))
}

fn path(kind: &str, id: &[u8]) -> io::Result<PathBuf> {
    Ok(folder()?.join(format!("{kind}-{}.bin", blake3::hash(id))))
}

pub(crate) fn host_path(project: &Path) -> io::Result<PathBuf> {
    path("host", project.as_os_str().as_encoded_bytes())
}

pub(crate) fn load(file: &Path) -> io::Result<Record> {
    let mut sealed = fs::read(file)?;
    if sealed.len() > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(serde_json::from_slice(&protect(&mut sealed, false)?)?)
}

impl Record {
    pub(crate) fn save(&self) -> io::Result<PathBuf> {
        let file = match self {
            Self::Host { project, .. } => host_path(project)?,
            Self::Invite { link, .. } => path("guest", link.room.as_deref().ok_or(io::ErrorKind::InvalidInput)?.as_bytes())?,
        };
        let sealed = protect(&mut serde_json::to_vec(self)?, true)?;
        fs::create_dir_all(folder()?)?;
        // Never overwrite another window's active host key.
        let mut handle = fs::OpenOptions::new().write(true).create_new(true).open(&file)?;
        use std::io::Write;
        if let Err(e) = handle.write_all(&sealed).and_then(|_| handle.sync_all()) {
            drop(handle);
            let _ = fs::remove_file(&file);
            return Err(e);
        }
        Ok(file)
    }
}

pub(crate) fn entries() -> Vec<(PathBuf, String)> {
    let Ok(files) = folder().and_then(fs::read_dir) else { return vec![] };
    files
        .flatten()
        .filter_map(|entry| {
            if !entry.file_name().to_string_lossy().starts_with("guest-") {
                return None;
            }
            let file = entry.path();
            let Record::Invite { name, .. } = load(&file).ok()? else { return None };
            Some((file, name))
        })
        .collect()
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    #[test]
    fn windows_profile_round_trip() {
        let mut plain = b"remember this project".to_vec();
        let mut sealed = protect(&mut plain, true).unwrap();
        assert!(!sealed.windows(plain.len()).any(|w| w == plain));
        assert_eq!(protect(&mut sealed, false).unwrap(), plain);
        let i = sealed.len() - 1;
        sealed[i] ^= 1;
        assert!(protect(&mut sealed, false).is_err());
    }
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires the public iroh network"]
fn reconnect_after_both_apps_restart() {
    use crate::{Collab, Role};
    use cocut_engine::Session;
    use std::{
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    let wake: crate::net::Wake = Arc::new(|| {});
    let project = std::env::temp_dir().join(format!("CoCut-{}-{}.fcproj", std::process::id(), iroh::SecretKey::generate().public()));
    fs::File::create_new(&project).unwrap();
    let mut prior = String::new();
    let mut guest_file = PathBuf::new();
    let mut host_file = PathBuf::new();
    for resume in [false, true] {
        let mut host = Collab::new("Ana", wake.clone());
        let mut guest = Collab::new("Ben", wake.clone());
        let mut hs = Session::default();
        let mut gs = Session::default();
        hs.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        hs.path = Some(project.to_str().unwrap().to_owned());
        let invite = host.saved_room(&mut hs, resume).unwrap();
        host_file = host.saved_host.clone().unwrap();
        thread::sleep(Duration::from_secs(5));
        if resume {
            assert_eq!(prior, invite);
            let Record::Invite { link, .. } = load(&guest_file).unwrap() else { panic!("not a guest") };
            guest.join(&mut gs, &link.to_string()).unwrap();
        } else {
            guest.join_with(&mut gs, &invite, true).unwrap();
            let room = JoinLink::parse(&invite).unwrap().room.unwrap();
            guest_file = path("guest", room.as_bytes()).unwrap();
            prior = invite;
        }
        let start = Instant::now();
        while guest.role() == Role::Joining && start.elapsed() < Duration::from_secs(40) {
            host.pump(&mut hs);
            guest.pump(&mut gs);
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(guest.role(), Role::Guest, "{:?}", guest.error);
        assert!(guest_file.exists());
        guest.leave(&mut gs);
        host.leave(&mut hs);
    }
    for file in [guest_file, host_file, project] {
        fs::remove_file(file).unwrap();
    }
}
