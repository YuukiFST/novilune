//! Phosphor icons, embedded.

use std::borrow::Cow;

use gpui::{AssetSource, Pixels, SharedString, Svg, prelude::*, svg};

macro_rules! icons {
    ($($variant:ident => $file:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($variant),+ }

        impl Icon {
            fn path(self) -> &'static str {
                match self { $(Icon::$variant => $file),+ }
            }
        }

        fn embedded(path: &str) -> Option<&'static [u8]> {
            match path {
                $($file => Some(include_bytes!(concat!("../assets/icons/", $file))),)+
                _ => None,
            }
        }
    };
}

icons! {
    Folder => "folder-simple.svg",
    FolderOpen => "folder-open.svg",
    Drives => "hard-drives.svg",
    History => "clock-counter-clockwise.svg",
    Gear => "gear-six.svg",
    CaretRight => "caret-right.svg",
    Check => "check.svg",
    Minus => "minus.svg",
    Refresh => "arrow-clockwise.svg",
    Shield => "shield.svg",
    Plus => "plus.svg",
    Close => "x.svg",
    Prohibit => "prohibit.svg",
    Copy => "copy.svg",
    Warning => "warning.svg",
}

pub fn icon(icon: Icon, size: Pixels) -> Svg {
    svg().path(icon.path()).size(size).flex_none()
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(embedded(path).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
