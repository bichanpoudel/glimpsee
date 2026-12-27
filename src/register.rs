//! Adds Glimpsee to the "Open with" list and the right-click menu of the current user.
//!
//! File Explorer and other file managers read the same registry entries. No default app is
//! changed: Windows only lets the user do that.
use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW,
    RegSetKeyValueW,
};
use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

const PROGID: &str = "Glimpsee.File";
const EXTENSIONS: &str = "pdf png jpg jpeg jfif gif webp bmp tif tiff ico svg \
    txt log md csv tsv json xml yaml yml toml ini cfg conf srt vtt html htm css js ts jsx tsx \
    rs py java kt c h cpp hpp cs go rb php swift sql sh bat ps1 lua dart";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn check(code: u32) -> io::Result<()> {
    match code {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// Registry entries below `HKEY_CURRENT_USER\<root>`; tests use a root of their own.
struct Registry<'a>(&'a str);

impl Registry<'_> {
    fn path(&self, key: &str) -> Vec<u16> {
        wide(&format!(r"{}\{key}", self.0))
    }

    /// Creates the key if needed. An empty name sets the key's default value.
    fn set(&self, key: &str, name: &str, value: &str) -> io::Result<()> {
        let (key, name, value) = (self.path(key), wide(name), wide(value));
        let bytes = (value.len() * 2) as u32;
        // SAFETY: all three strings end in a zero and outlive the call.
        check(unsafe {
            let (key, name) = (key.as_ptr(), name.as_ptr());
            RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ, value.as_ptr().cast(), bytes)
        })
    }

    fn get(&self, key: &str, name: &str) -> Option<String> {
        let (key, name) = (self.path(key), wide(name));
        let mut buffer = vec![0u16; 2048];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: `bytes` holds the size of `buffer`, and Windows writes no more than that.
        let code = unsafe {
            let (key, name, out) = (key.as_ptr(), name.as_ptr(), buffer.as_mut_ptr().cast());
            RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, null_mut(), out, &mut bytes)
        };
        check(code).ok()?;
        let end = buffer.iter().position(|c| *c == 0)?;
        Some(String::from_utf16_lossy(&buffer[..end]))
    }

    fn remove_key(&self, key: &str) -> io::Result<()> {
        let key = self.path(key);
        // SAFETY: the string ends in a zero and outlives the call.
        match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            code => check(code),
        }
    }

    fn remove_value(&self, key: &str, name: &str) -> io::Result<()> {
        let (key, name) = (self.path(key), wide(name));
        // SAFETY: both strings end in a zero and outlive the call.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            code => check(code),
        }
    }

    fn add(&self, exe: &Path) -> io::Result<()> {
        let exe = exe.to_string_lossy();
        let command = command(&exe);
        let icon = format!("\"{exe}\",0");
        let progid = format!(r"Classes\{PROGID}");
        let app = r"Classes\Applications\glimpsee.exe";
        let menu = r"Classes\*\shell\Glimpsee";
        let about = r"Glimpsee\Capabilities";

        self.set(&progid, "", "File")?;
        self.set(&format!(r"{progid}\Application"), "ApplicationName", "Glimpsee")?;
        self.set(&format!(r"{progid}\Application"), "ApplicationIcon", &icon)?;
        self.set(&format!(r"{progid}\DefaultIcon"), "", &icon)?;
        self.set(&format!(r"{progid}\shell\open\command"), "", &command)?;

        self.set(app, "FriendlyAppName", "Glimpsee")?;
        self.set(&format!(r"{app}\shell\open\command"), "", &command)?;

        self.set(menu, "", "Open with Glimpsee")?;
        self.set(menu, "Icon", &icon)?;
        self.set(&format!(r"{menu}\command"), "", &command)?;

        self.set(about, "ApplicationName", "Glimpsee")?;
        self.set(about, "ApplicationDescription", "Fast viewer for PDFs, images and text")?;
        for ext in EXTENSIONS.split_whitespace() {
            self.set(&format!(r"Classes\.{ext}\OpenWithProgids"), PROGID, "")?;
            self.set(&format!(r"{app}\SupportedTypes"), &format!(".{ext}"), "")?;
            self.set(&format!(r"{about}\FileAssociations"), &format!(".{ext}"), PROGID)?;
        }
        self.set("RegisteredApplications", "Glimpsee", r"Software\Glimpsee\Capabilities")
    }

    fn remove(&self) -> io::Result<()> {
        self.remove_value("RegisteredApplications", "Glimpsee")?;
        for ext in EXTENSIONS.split_whitespace() {
            self.remove_value(&format!(r"Classes\.{ext}\OpenWithProgids"), PROGID)?;
        }
        self.remove_key("Glimpsee")?;
        self.remove_key(r"Classes\*\shell\Glimpsee")?;
        self.remove_key(r"Classes\Applications\glimpsee.exe")?;
        self.remove_key(&format!(r"Classes\{PROGID}"))
    }

    fn points_to(&self, exe: &Path) -> bool {
        self.get(&format!(r"Classes\{PROGID}\shell\open\command"), "")
            .is_some_and(|c| c.eq_ignore_ascii_case(&command(&exe.to_string_lossy())))
    }
}

fn command(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

const USER: Registry = Registry("Software");

fn tell_windows() {
    // SAFETY: this event takes no item pointers.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) }
}

pub fn add() -> io::Result<()> {
    USER.add(&std::env::current_exe()?)?;
    tell_windows();
    Ok(())
}

pub fn remove() -> io::Result<()> {
    USER.remove()?;
    tell_windows();
    Ok(())
}

/// False if Glimpsee was moved since, so that it can be added again from its new place.
pub fn is_added() -> bool {
    std::env::current_exe().is_ok_and(|exe| USER.points_to(&exe))
}

/// Opens the Windows page where the user can make Glimpsee the default app.
pub fn choose_defaults() -> io::Result<()> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:defaultapps?registeredAppUser=Glimpsee")
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_and_removes_only_its_own_entries() {
        let root = format!(r"Software\GlimpseeTest{}", std::process::id());
        let r = Registry(&root);
        let exe = Path::new(r"C:\Some folder\glimpsee.exe");
        r.set(r"Classes\.pdf\OpenWithProgids", "Other.App", "").unwrap();
        r.set("RegisteredApplications", "Other", "x").unwrap();

        r.add(exe).unwrap();
        assert!(r.points_to(exe));
        assert!(!r.points_to(Path::new(r"C:\Moved\glimpsee.exe")));
        assert_eq!(
            r.get(r"Classes\*\shell\Glimpsee\command", "").as_deref(),
            Some(r#""C:\Some folder\glimpsee.exe" "%1""#)
        );
        assert!(r.get(r"Classes\.pdf\OpenWithProgids", PROGID).is_some());

        r.remove().unwrap();
        r.remove().unwrap();
        assert!(!r.points_to(exe));
        assert!(r.get(r"Classes\*\shell\Glimpsee", "").is_none());
        assert!(r.get(r"Classes\.pdf\OpenWithProgids", PROGID).is_none());
        assert!(r.get(r"Classes\.pdf\OpenWithProgids", "Other.App").is_some());
        assert_eq!(r.get("RegisteredApplications", "Other").as_deref(), Some("x"));

        let root = wide(&root);
        // SAFETY: the string ends in a zero and outlives the call.
        check(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, root.as_ptr()) }).unwrap();
    }
}
