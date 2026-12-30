use iced::{Color, Theme, color};
use std::{fs, path::Path};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub light: bool,
    pub bg: Color,
    pub panel: Color,
    pub tile: Color,
    pub dim: Color,
    pub ink: Color,
    pub accent: Color,
    pub hover: Color,
    pub selected: Color,
    pub edge: Color,
    pub field: Color,
    pub highlight: Color,
}

impl Appearance {
    pub fn load() -> Self {
        #[cfg(feature = "ui-smoke")]
        if let Ok(name) = std::env::var("ORIGIN_TEST_THEME") {
            return Self::parse(&name);
        }
        dirs::config_dir()
            .map(|dir| Self::read(&dir))
            .unwrap_or_default()
    }

    fn parse(name: &str) -> Self {
        if name.trim() == "light" {
            Self::Light
        } else {
            Self::Dark
        }
    }
    fn read(dir: &Path) -> Self {
        fs::read_to_string(dir.join("Origin/appearance.txt"))
            .map(|s| Self::parse(&s))
            .unwrap_or_default()
    }
    fn save(self, dir: &Path) -> std::io::Result<()> {
        let root = dir.join("Origin");
        fs::create_dir_all(&root)?;
        fs::write(
            root.join("appearance.txt"),
            if self == Self::Light { "light" } else { "dark" },
        )
    }

    pub fn toggle(&mut self) -> std::io::Result<()> {
        *self = if *self == Self::Dark {
            Self::Light
        } else {
            Self::Dark
        };
        self.save(&dirs::config_dir().ok_or_else(|| std::io::Error::other("No config folder"))?)
    }

    pub fn theme(self) -> Theme {
        if self == Self::Light {
            Theme::Light
        } else {
            Theme::Dark
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                light: true,
                bg: color!(0xf8f9fc),
                panel: color!(0xedeef6),
                tile: color!(0xe3e5f0),
                dim: color!(0x555d71),
                ink: color!(0x202237),
                accent: color!(0x5838b8),
                hover: color!(0xdcdfee),
                selected: color!(0xe0d9ff),
                edge: color!(0xc8cbd9),
                field: Color::WHITE,
                highlight: color!(0x48309d),
            },
            Self::Dark => Palette {
                light: false,
                bg: color!(0x14151b),
                panel: color!(0x1c1e27),
                tile: color!(0x282b37),
                dim: color!(0xaab0c2),
                ink: color!(0xf1f2f8),
                accent: color!(0xbca9ff),
                hover: color!(0x393d50),
                selected: color!(0x36304e),
                edge: color!(0x373947),
                field: color!(0x282b37),
                highlight: color!(0xd3c7ff),
            },
        }
    }
}

#[test]
fn preference_survives_restart_and_invalid_settings() -> std::io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    assert_eq!(Appearance::read(dir), Appearance::Dark);
    for a in [Appearance::Light, Appearance::Dark] {
        a.save(dir)?;
        assert_eq!(Appearance::read(dir), a);
    }
    fs::write(dir.join("Origin/appearance.txt"), "unknown")?;
    assert_eq!(Appearance::read(dir), Appearance::Dark);
    Ok(())
}
