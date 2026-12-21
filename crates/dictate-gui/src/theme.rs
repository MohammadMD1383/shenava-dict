use gpui::{Hsla, rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: Hsla,
    pub sidebar_bg: Hsla,
    pub card_bg: Hsla,
    pub elevated_bg: Hsla,
    pub input_bg: Hsla,
    pub border: Hsla,
    pub border_focus: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_text: Hsla,
    pub accent_bg: Hsla,
    pub success: Hsla,
    pub success_bg: Hsla,
    pub warning: Hsla,
    pub warning_bg: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
}

impl Theme {
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Self {
            bg: rgb(0x111318).into(),
            sidebar_bg: rgb(0x161920).into(),
            card_bg: rgb(0x1b1f28).into(),
            elevated_bg: rgb(0x232834).into(),
            input_bg: rgb(0x13161c).into(),
            border: rgb(0x2a303d).into(),
            border_focus: rgb(0x5b8cff).into(),
            text: rgb(0xe8ecf4).into(),
            text_muted: rgb(0x949db0).into(),
            accent: rgb(0x4f7df3).into(),
            accent_hover: rgb(0x638df6).into(),
            accent_text: rgb(0xffffff).into(),
            accent_bg: rgb(0x1f2d4d).into(),
            success: rgb(0x34d399).into(),
            success_bg: rgb(0x132f28).into(),
            warning: rgb(0xfbbf24).into(),
            warning_bg: rgb(0x332813).into(),
            danger: rgb(0xf87171).into(),
            danger_bg: rgb(0x38191d).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            bg: rgb(0xf5f6f8).into(),
            sidebar_bg: rgb(0xecedf1).into(),
            card_bg: rgb(0xffffff).into(),
            elevated_bg: rgb(0xe4e7ee).into(),
            input_bg: rgb(0xf8f9fb).into(),
            border: rgb(0xd5dae4).into(),
            border_focus: rgb(0x3b6ce8).into(),
            text: rgb(0x181b22).into(),
            text_muted: rgb(0x5d6678).into(),
            accent: rgb(0x3b6ce8).into(),
            accent_hover: rgb(0x2f5cd0).into(),
            accent_text: rgb(0xffffff).into(),
            accent_bg: rgb(0xe5ecfc).into(),
            success: rgb(0x059669).into(),
            success_bg: rgb(0xdcfce7).into(),
            warning: rgb(0xd97706).into(),
            warning_bg: rgb(0xfef3c7).into(),
            danger: rgb(0xdc2626).into(),
            danger_bg: rgb(0xfee2e2).into(),
        }
    }
}
