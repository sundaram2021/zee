use super::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) enum Theme {
    #[default]
    System,
    Light,
    Dark,
}
impl Theme {
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
    pub fn dark(self, system: bool) -> bool {
        match self {
            Self::System => system,
            Self::Dark => true,
            Self::Light => false,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub access: Access,
    pub theme: Theme,
    #[serde(deserialize_with = "read_agents")]
    pub agents: [harness::Options; ALL.len()],
    pub recent_models: [Vec<String>; ALL.len()],
    pub editor_size: i32,
    pub restore: bool,
    pub auto_update: bool,
    pub auto_sync: bool,
    pub line_numbers: bool,
    pub wrap: bool,
}
// Existing settings have three slots in stable provider order.
fn read_agents<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<[harness::Options; ALL.len()], D::Error> {
    let mut saved = Vec::<harness::Options>::deserialize(d)?.into_iter();
    Ok(std::array::from_fn(|_| saved.next().unwrap_or_default()))
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            access: Access::Default,
            theme: Theme::System,
            agents: Default::default(),
            recent_models: Default::default(),
            editor_size: 14,
            restore: true,
            auto_update: crate::release::DEFAULT_AUTO_UPDATE,
            auto_sync: true,
            line_numbers: true,
            wrap: false,
        }
    }
}
impl Settings {
    pub fn load(home: &Path) -> Self {
        let restricted = || Self {
            access: Access::Restricted,
            auto_update: false,
            ..Self::default()
        };
        let mut value: Self = match fs::read(home.join("settings.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| restricted()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => restricted(),
        };
        if value.access == Access::Full || value.agents.iter().any(|a| a.legacy_plan) {
            value.access = Access::Restricted;
        }
        value.editor_size = value.editor_size.clamp(12, 22);
        value
    }
}
const LIGHT: [u32; 14] = [
    0xffffff, 0xf6f7f9, 0xf9fafb, 0xe8ecf1, 0xdde1e7, 0x191d24, 0x525e70, 0xa53d08, 0x136a52,
    0x325ea0, 0xad333b, 0xfcf0e8, 0xffffff, 0xc6ddfb,
];
const DARK: [u32; 14] = [
    0x15171b, 0x101216, 0x1d2026, 0x272c34, 0x323740, 0xedf0f4, 0xacb5c3, 0xffad73, 0x81c6aa,
    0x99bff5, 0xff9298, 0x382a24, 0x1b1918, 0x374d6c,
];
pub fn apply(dark: bool) {
    let colors = if dark { DARK } else { LIGHT };
    let [r, g, b] = rgb(colors[0]);
    app::background(r, g, b);
    let [r, g, b] = rgb(colors[2]);
    app::background2(r, g, b);
    let [r, g, b] = rgb(colors[5]);
    app::foreground(r, g, b);
    let [r, g, b] = rgb(colors[13]);
    app::set_selection_color(r, g, b);
    for (i, value) in colors.into_iter().enumerate() {
        let [r, g, b] = rgb(value);
        app::set_color(Color::by_index(16 + i as u8), r, g, b);
    }
}
fn rgb(value: u32) -> [u8; 3] {
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

// Only on startup, returning focus, or selecting System. No timer or daemon.
fn query(exe: &str, args: &[&str]) -> Option<String> {
    let bytes = crate::process::run(
        &std::env::temp_dir(),
        exe,
        args,
        None,
        &Stop::default(),
        2,
        |_| Ok(()),
    )
    .ok()?;
    Some(String::from_utf8_lossy(&bytes).trim().to_ascii_lowercase())
}
#[cfg(target_os = "windows")]
pub fn system_dark() -> bool {
    query(
        "reg.exe",
        &[
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "/v",
            "AppsUseLightTheme",
        ],
    )
    .is_some_and(|s| s.split_whitespace().last() == Some("0x0"))
}
#[cfg(target_os = "macos")]
pub fn system_dark() -> bool {
    query("defaults", &["read", "-g", "AppleInterfaceStyle"]).is_some_and(|s| s == "dark")
}
#[cfg(target_os = "linux")]
pub fn system_dark() -> bool {
    if let Ok(theme) = std::env::var("GTK_THEME") {
        return theme.to_lowercase().contains("dark");
    }
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        && let Some(s) = query(
            "gdbus",
            &[
                "call",
                "--session",
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                "org.freedesktop.portal.Settings.Read",
                "org.freedesktop.appearance",
                "color-scheme",
            ],
        )
    {
        if s.contains("uint32 1") {
            return true;
        }
        if s.contains("uint32 2") {
            return false;
        }
    }
    if std::env::var_os("KDE_FULL_SESSION").is_some()
        && let Some(dir) = dirs::config_dir()
        && let Ok(config) = fs::read_to_string(dir.join("kdeglobals"))
        && let Some(line) = config.lines().find(|s| s.starts_with("ColorScheme="))
    {
        return line.to_lowercase().contains("dark");
    }
    if let Some(value) = query(
        "gsettings",
        &["get", "org.gnome.desktop.interface", "color-scheme"],
    ) {
        if value.contains("prefer-dark") {
            return true;
        }
        if value.contains("prefer-light") {
            return false;
        }
    }
    query(
        "gsettings",
        &["get", "org.gnome.desktop.interface", "gtk-theme"],
    )
    .is_some_and(|s| s.contains("dark"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_updates_default_on_but_respect_opt_out_and_invalid_settings() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let file = home.join("settings.json");
        assert!(Settings::load(home).auto_update);
        fs::write(&file, r#"{"restore":false}"#)?;
        let mut legacy = Settings::load(home);
        assert!(legacy.auto_update);
        legacy.auto_update = false;
        workspace::save(&file, &legacy)?;
        let saved = Settings::load(home);
        assert!(!saved.restore && !saved.auto_update);
        fs::write(file, "invalid")?;
        assert!(!Settings::load(home).auto_update);
        Ok(())
    }
    #[test]
    fn system_default_persistence_and_damaged_preferences() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = Settings::load(dir.path());
        assert_eq!(s.theme, Theme::System);
        assert!(s.theme.dark(true));
        assert!(!s.theme.dark(false));
        let file = dir.path().join("settings.json");
        workspace::save(
            &file,
            &Settings {
                theme: Theme::Dark,
                editor_size: 18,
                ..Default::default()
            },
        )?;
        let saved = Settings::load(dir.path());
        assert!(saved.theme.dark(false));
        assert_eq!(saved.editor_size, 18);
        assert!(!Theme::Light.dark(true));
        fs::write(&file, b"{\"editor_size\":4000}")?;
        assert_eq!(Settings::load(dir.path()).editor_size, 22);
        fs::write(file, b"oops")?;
        assert_eq!(Settings::load(dir.path()).theme, Theme::System);
        Ok(())
    }
    #[test]
    fn restart_never_restores_elevated_access() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.json");
        assert_eq!(Settings::load(dir.path()).access, Access::Default);
        for raw in [
            r#"{"access":"Full"}"#,
            r#"{"access":"Restricted"}"#,
            r#"{"access":"unknown"}"#,
            "{",
        ] {
            fs::write(&file, raw)?;
            assert_eq!(Settings::load(dir.path()).access, Access::Restricted);
        }
        Ok(())
    }
    #[test]
    fn three_agent_profiles_migrate_to_eco() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("settings.json"),
            r#"{"theme":"Dark","agents":[{"model":"custom"},{"plan":true},{"extended":true}]}"#,
        )?;
        let s = Settings::load(dir.path());
        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(s.agents[0].model, "custom");
        assert_eq!(s.access, Access::Restricted);
        assert!(s.agents[2].extended);
        assert_eq!(s.agents[3].power, harness::opencode::Power::Eco);
        Ok(())
    }
    #[test]
    fn both_palettes_keep_text_legible() {
        fn luma(c: u32) -> f64 {
            let [r, g, b] = rgb(c).map(|v| {
                let f = v as f64 / 255.;
                if f <= 0.04045 {
                    f / 12.92
                } else {
                    ((f + 0.055) / 1.055).powf(2.4)
                }
            });
            r * 0.2126 + g * 0.7152 + b * 0.0722
        }
        for palette in [LIGHT, DARK] {
            for (surface, text) in [
                (0, 5),
                (0, 6),
                (1, 6),
                (2, 6),
                (3, 5),
                (3, 7),
                (3, 10),
                (11, 7),
                (13, 5),
                (7, 12),
                (0, 7),
                (0, 8),
                (0, 9),
                (0, 10),
            ] {
                let a = luma(palette[surface]);
                let b = luma(palette[text]);
                assert!(
                    (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                    "{surface} {text}"
                );
            }
        }
    }
}
