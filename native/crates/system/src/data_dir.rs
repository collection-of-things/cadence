use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

const APP_DIR_NAME: &str = "cadence";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    Macos,
    Linux,
    Windows,
    OtherUnix,
}

fn current_platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::Macos
    } else if cfg!(target_os = "windows") {
        Platform::Windows
    } else if cfg!(target_os = "linux") {
        Platform::Linux
    } else {
        Platform::OtherUnix
    }
}

fn non_empty(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home(get: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty(get("HOME")).or_else(|| non_empty(get("USERPROFILE"))).or_else(|| {
        let drive = get("HOMEDRIVE")?;
        let path = get("HOMEPATH")?;
        if drive.is_empty() || path.is_empty() {
            return None;
        }
        let mut combined = drive;
        combined.push(path);
        Some(PathBuf::from(combined))
    })
}

fn data_dir_for(platform: Platform, get: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(override_dir) = non_empty(get("CADENCE_USER_DATA")) {
        return override_dir;
    }
    match platform {
        Platform::Macos => home(&get).unwrap_or_else(|| PathBuf::from("/")).join("Library").join("Application Support").join(APP_DIR_NAME),
        Platform::Linux | Platform::OtherUnix => {
            let xdg = non_empty(get("XDG_CONFIG_HOME")).filter(|path| path.is_absolute());
            let base = xdg.unwrap_or_else(|| home(&get).unwrap_or_else(|| PathBuf::from("/")).join(".config"));
            base.join(APP_DIR_NAME)
        }
        Platform::Windows => {
            let base = non_empty(get("APPDATA"))
                .unwrap_or_else(|| home(&get).unwrap_or_else(|| PathBuf::from(r"C:\")).join("AppData").join("Roaming"));
            base.join(APP_DIR_NAME)
        }
    }
}

/// The profile directory shared with the Electron app.
///
/// Electron Cadence calls `app.setName("cadence")` before touching `userData` in both development
/// and packaged launches, so both use the lowercase `cadence` directory. `CADENCE_USER_DATA`
/// wins exactly as the Electron override does; an empty value is ignored.
pub fn data_dir() -> PathBuf {
    data_dir_for(current_platform(), |key| env::var_os(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn override_wins_and_empty_override_is_ignored() {
        let with_override = env(&[("CADENCE_USER_DATA", "/tmp/custom cadence"), ("HOME", "/home/a")]);
        assert_eq!(data_dir_for(Platform::Linux, with_override), PathBuf::from("/tmp/custom cadence"));

        let empty_override = env(&[("CADENCE_USER_DATA", ""), ("HOME", "/home/a")]);
        assert_eq!(data_dir_for(Platform::Linux, empty_override), PathBuf::from("/home/a/.config/cadence"));
    }

    #[test]
    fn linux_uses_xdg_config_home_when_absolute() {
        let xdg = env(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/home/a")]);
        assert_eq!(data_dir_for(Platform::Linux, xdg), PathBuf::from("/xdg/cadence"));

        let relative = env(&[("XDG_CONFIG_HOME", "relative"), ("HOME", "/home/a")]);
        assert_eq!(data_dir_for(Platform::Linux, relative), PathBuf::from("/home/a/.config/cadence"));
    }

    #[test]
    fn macos_uses_lowercase_cadence_in_application_support() {
        let mac = env(&[("HOME", "/Users/a")]);
        assert_eq!(data_dir_for(Platform::Macos, mac), PathBuf::from("/Users/a/Library/Application Support/cadence"));
    }

    #[test]
    fn windows_uses_roaming_appdata_and_its_fallback() {
        let appdata = env(&[("APPDATA", r"C:\Users\a\AppData\Roaming")]);
        assert_eq!(data_dir_for(Platform::Windows, appdata), PathBuf::from(r"C:\Users\a\AppData\Roaming").join("cadence"));

        let fallback = env(&[("USERPROFILE", r"C:\Users\a")]);
        assert_eq!(data_dir_for(Platform::Windows, fallback), PathBuf::from(r"C:\Users\a").join("AppData").join("Roaming").join("cadence"));
    }
}
