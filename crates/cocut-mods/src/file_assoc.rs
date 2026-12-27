//! Pure string generators for `.cocut` OS file-association manifests (Windows `.reg` & Linux MIME/desktop).
//!
//! No registry writes or OS commands are executed by this module.

use serde::{Deserialize, Serialize};

/// Canonical CoCut project file extension (without leading dot).
pub const PROJECT_EXTENSION: &str = "cocut";

/// Canonical MIME type for `.cocut` project files.
pub const PROJECT_MIME_TYPE: &str = "application/x-cocut-project";

/// Registration metadata used to emit platform file-association manifests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAssocSpec {
    pub extension: String,
    pub mime_type: String,
    pub prog_id: String,
    pub display_name: String,
    pub executable_path: String,
    pub icon_path: String,
}

impl FileAssocSpec {
    /// Default `.cocut` association metadata targeting `executable_path`.
    pub fn cocut_default(executable_path: impl Into<String>) -> Self {
        let exe = executable_path.into();
        let icon_path = exe.clone();
        Self {
            extension: PROJECT_EXTENSION.into(),
            mime_type: PROJECT_MIME_TYPE.into(),
            prog_id: "CoCut.Project.1".into(),
            display_name: "CoCut Studio Project".into(),
            executable_path: exe,
            icon_path,
        }
    }
}

/// Generated cross-platform association bundle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAssocBundle {
    pub windows_reg: String,
    pub linux_mime_xml: String,
    pub linux_desktop: String,
}

/// Generate a per-user Windows Registry Editor v5.00 snippet for `.cocut` association.
pub fn generate_windows_registry_script(spec: &FileAssocSpec) -> String {
    let ext = spec.extension.trim_start_matches('.');
    let exe = escape_reg_string(&spec.executable_path);
    let icon = escape_reg_string(&spec.icon_path);
    let prog = &spec.prog_id;
    let display = escape_reg_string(&spec.display_name);
    let mime = escape_reg_string(&spec.mime_type);
    format!(
        "Windows Registry Editor Version 5.00\r\n\
         \r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\.{ext}]\r\n\
         @=\"{prog}\"\r\n\
         \"Content Type\"=\"{mime}\"\r\n\
         \r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\{prog}]\r\n\
         @=\"{display}\"\r\n\
         \r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\{prog}\\DefaultIcon]\r\n\
         @=\"\\\"{icon}\\\",0\"\r\n\
         \r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\{prog}\\shell\\open\\command]\r\n\
         @=\"\\\"{exe}\\\" \\\"%1\\\"\"\r\n"
    )
}

/// Generate a FreeDesktop `shared-mime-info` XML definition for `.cocut` files.
pub fn generate_linux_mime_xml(spec: &FileAssocSpec) -> String {
    let ext = spec.extension.trim_start_matches('.');
    let mime = escape_xml(&spec.mime_type);
    let display = escape_xml(&spec.display_name);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n\
           <mime-type type=\"{mime}\">\n\
             <comment>{display}</comment>\n\
             <glob pattern=\"*.{ext}\"/>\n\
           </mime-type>\n\
         </mime-info>\n"
    )
}

/// Generate a FreeDesktop `.desktop` launcher entry advertising `.cocut` MIME handling.
pub fn generate_linux_desktop_entry(spec: &FileAssocSpec) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=CoCut\n\
         Comment={}\n\
         Exec=\"{}\" %f\n\
         Icon={}\n\
         Terminal=false\n\
         Categories=AudioVideo;Video;Graphics;\n\
         MimeType={};\n",
        spec.display_name, spec.executable_path, spec.icon_path, spec.mime_type
    )
}

/// Generate all three platform helper manifests in one call.
pub fn generate_file_assoc_bundle(spec: &FileAssocSpec) -> FileAssocBundle {
    FileAssocBundle {
        windows_reg: generate_windows_registry_script(spec),
        linux_mime_xml: generate_linux_mime_xml(spec),
        linux_desktop: generate_linux_desktop_entry(spec),
    }
}

fn escape_reg_string(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"")
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use crate::file_assoc::{FileAssocSpec, PROJECT_EXTENSION, PROJECT_MIME_TYPE, generate_file_assoc_bundle};

    #[test]
    fn generates_valid_windows_and_linux_file_assoc_snippets() {
        let spec = FileAssocSpec::cocut_default(r"C:\Program Files\CoCut\CoCut.exe");
        let bundle = generate_file_assoc_bundle(&spec);

        assert!(bundle.windows_reg.starts_with("Windows Registry Editor Version 5.00"));
        assert!(bundle.windows_reg.contains(&format!(".{PROJECT_EXTENSION}")));
        assert!(bundle.windows_reg.contains(r"C:\\Program Files\\CoCut\\CoCut.exe"));
        assert!(bundle.windows_reg.contains(PROJECT_MIME_TYPE));

        assert!(bundle.linux_mime_xml.contains("<glob pattern=\"*.cocut\"/>"));
        assert!(bundle.linux_mime_xml.contains(PROJECT_MIME_TYPE));

        assert!(bundle.linux_desktop.contains("[Desktop Entry]"));
        assert!(bundle.linux_desktop.contains(&format!("MimeType={PROJECT_MIME_TYPE};")));
    }
}
