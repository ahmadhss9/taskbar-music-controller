use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell, ffi::OsStr, io, os::windows::ffi::OsStrExt, path::PathBuf, ptr::null_mut,
};
use windows_sys::{
    Win32::{Foundation::ERROR_FILE_NOT_FOUND, System::Registry::*},
    w,
};

pub const DEFAULT_ACCENT: u32 = 0x80C9EA;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
    Midnight,
    Moss,
    Sand,
    Frost,
}

impl Theme {
    pub const ALL: [Self; 7] = [
        Self::System,
        Self::Dark,
        Self::Light,
        Self::Midnight,
        Self::Moss,
        Self::Sand,
        Self::Frost,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Follow Windows",
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Midnight => "Midnight",
            Self::Moss => "Moss",
            Self::Sand => "Sand",
            Self::Frost => "Frost",
        }
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub enum Finish {
    #[default]
    Solid,
    Glass,
    Translucent,
    Borderless,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    pub finish: Finish,
    pub opacity: u8,
    pub scale: u16,
    pub width: u16,
    pub text_size: u16,
    pub accent: u32,
    pub theme_accent: Option<bool>,
    pub hover_details: bool,
    pub track_details: bool,
    pub hide_idle: bool,
    pub position: Option<(String, u16)>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            finish: Finish::Solid,
            opacity: 100,
            scale: 100,
            width: 196,
            text_size: 12,
            accent: DEFAULT_ACCENT,
            theme_accent: None,
            hover_details: true,
            track_details: false,
            hide_idle: false,
            position: None,
        }
    }
}

thread_local! {
    pub static CONFIG: RefCell<Config> = RefCell::new(Config::load());
}

impl Config {
    fn path() -> io::Result<PathBuf> {
        let root = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA"))?;
        Ok(PathBuf::from(root)
            .join("TaskbarMusic")
            .join("settings.json"))
    }

    fn load() -> Self {
        let mut config: Self = Self::path()
            .ok()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        config.opacity = config.opacity.clamp(40, 100);
        config.scale = config.scale.clamp(50, 150);
        config.width = config.width.clamp(144, 400);
        config.text_size = config.text_size.clamp(9, 15);
        config.accent &= 0xFFFFFF;
        config
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path()?;
        let temp = path.with_extension("tmp");
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(temp, path)
    }

    pub fn uses_theme_accent(&self) -> bool {
        self.theme_accent.unwrap_or(self.accent == DEFAULT_ACCENT)
    }

    pub fn colors(&self, taskbar: Option<u32>) -> (u32, u32) {
        let (panel, preset_accent) = match self.theme {
            Theme::Midnight => (0x172237, 0x8FC6FF),
            Theme::Moss => (0x202D27, 0xA7DEB8),
            Theme::Sand => (0xF6EBDD, 0x9E4B29),
            Theme::Frost => (0xE8F3F6, 0x17697C),
            _ if self.light() => (0xF3F3F3, 0x176CA2),
            _ => (0x202020, DEFAULT_ACCENT),
        };
        let native = self.theme == Theme::System || matches!(self.finish, Finish::Borderless);
        let panel = if native {
            taskbar.unwrap_or(panel)
        } else {
            panel
        };
        let accent = if self.uses_theme_accent() {
            preset_accent
        } else {
            self.accent
        };
        (panel, accent)
    }

    fn light(&self) -> bool {
        match self.theme {
            Theme::Dark | Theme::Midnight | Theme::Moss => false,
            Theme::Light | Theme::Sand | Theme::Frost => true,
            Theme::System => {
                let mut value = 0u32;
                let mut size = 4;
                let status = unsafe {
                    RegGetValueW(
                        HKEY_CURRENT_USER,
                        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                        w!("SystemUsesLightTheme"),
                        RRF_RT_REG_DWORD,
                        null_mut(),
                        (&mut value as *mut u32).cast(),
                        &mut size,
                    )
                };
                status == 0 && value != 0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, Theme};

    #[test]
    fn older_custom_accents_survive_a_theme_upgrade() {
        let config: Config =
            serde_json::from_str(r#"{"theme":"Midnight","accent":660510}"#).unwrap();
        assert_eq!(config.theme.label(), Theme::Midnight.label());
        assert_eq!(config.colors(None), (0x172237, 0x0A141E));
        assert!(config.hover_details);
    }

    #[test]
    fn presets_supply_their_own_accent() {
        let config = Config {
            theme: Theme::Moss,
            ..Config::default()
        };
        assert_eq!(config.colors(None), (0x202D27, 0xA7DEB8));
    }
}

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("TaskbarMusic");

pub fn startup_enabled() -> bool {
    let mut size = 0;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) == 0
    }
}

pub fn set_startup(enabled: bool) -> io::Result<()> {
    let status = if enabled {
        let mut command = std::ffi::OsString::from("\"");
        command.push(std::env::current_exe()?);
        command.push("\" --startup");
        let command = wide(command);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }
    };
    if status == 0 || (!enabled && status == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}
