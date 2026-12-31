//! Persist the unshifted key separately from the modifiers. The same character
//! typed with Option, Shift or an IME is not a reliable registration identity.
use super::Fault;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Key {
    modifiers: u8,
    primary: u8,
}

impl Key {
    pub const CTRL: u8 = 1;
    pub const ALT: u8 = 2;
    pub const SHIFT: u8 = 4;
    pub const CMD: u8 = 8;

    pub const V: Self = Self::legacy(b'V');
    pub const B: Self = Self::legacy(b'B');
    pub const K: Self = Self::legacy(b'K');
    pub const J: Self = Self::legacy(b'J');
    pub const H: Self = Self::legacy(b'H');
    pub const Y: Self = Self::legacy(b'Y');

    pub const DEFAULT_PANEL: Self = if cfg!(any(target_os = "macos", windows)) {
        Self {
            modifiers: Self::ALT,
            primary: b'V',
        }
    } else {
        Self::V
    };

    const fn legacy(primary: u8) -> Self {
        Self {
            modifiers: Self::CTRL | Self::ALT,
            primary,
        }
    }

    pub(super) const PRIMARY: &'static [u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789`-=[]\\;',./ ";
    const LEGACY: &'static [u8] = b"VBKJHY";

    pub fn new(modifiers: u8, primary: char) -> Result<Self, &'static str> {
        let key = Self::portable(modifiers, primary)?;
        key.allowed()?;
        Ok(key)
    }

    fn portable(modifiers: u8, primary: char) -> Result<Self, &'static str> {
        if modifiers & !(Self::CTRL | Self::ALT | Self::SHIFT | Self::CMD) != 0 {
            return Err("不支持此修饰键");
        }
        if modifiers & !Self::SHIFT == 0 {
            return Err(if cfg!(target_os = "macos") {
                "请同时按住 Control、Option 或 Command"
            } else {
                "请同时按住 Ctrl 或 Alt"
            });
        }
        if primary == '\t' {
            return Err("Tab 用于切换窗口或焦点，请换一个主键");
        }
        if !primary.is_ascii() {
            return Err("请使用字母、数字、标点或空格键");
        }
        let primary = primary.to_ascii_uppercase() as u8;
        if !Self::PRIMARY.contains(&primary) {
            return Err("请使用字母、数字、标点或空格键");
        }
        if matches!(modifiers, Self::CTRL | Self::CMD) {
            match primary {
                b'V' => return Err("请保留系统粘贴快捷键，可再加 Shift"),
                b'C' | b'X' => return Err("请保留系统复制和剪切快捷键"),
                b' ' => return Err("请保留系统搜索或输入法切换快捷键"),
                _ => (),
            }
        }
        Ok(Self { modifiers, primary })
    }

    // A saved shortcut can come from a different platform. A local reservation
    // prevents registration without making the rest of that library unreadable.
    fn allowed(self) -> Result<(), &'static str> {
        let m = self.modifiers;
        if cfg!(windows) && m & Self::CMD != 0 {
            return Err("Win 组合键由 Windows 保留，请改用 Ctrl 或 Alt");
        }
        if cfg!(windows) && m == Self::ALT && self.primary == b' ' {
            return Err("Alt+空格用于打开窗口菜单，请换一个组合");
        }
        if cfg!(target_os = "macos") {
            if m == Self::CMD && matches!(self.primary, b'Q' | b'H' | b'M' | b'W' | b'`')
                || m == Self::CMD | Self::SHIFT && matches!(self.primary, b'Q' | b'3'..=b'5')
                || m == Self::CMD | Self::CTRL && matches!(self.primary, b'Q' | b' ')
                || m == Self::CMD | Self::ALT | Self::SHIFT && self.primary == b'V'
            {
                return Err("请保留 macOS 常用快捷键，换一个组合");
            }
            if m == Self::CTRL | Self::ALT && self.primary == b' ' {
                return Err("请保留输入法或辅助功能快捷键");
            }
        }
        Ok(())
    }

    pub(super) fn registration(self) -> Result<Self, Fault> {
        self.allowed().map_err(|_| Fault::Unsupported)?;
        Ok(self)
    }

    pub fn modifiers(self) -> u8 {
        self.modifiers
    }

    pub fn primary(self) -> char {
        char::from(self.primary)
    }

    pub fn display_parts(self) -> Vec<String> {
        let labels = if cfg!(target_os = "macos") {
            ["⌃", "⌥", "⇧", "⌘"]
        } else {
            [
                "Ctrl",
                "Alt",
                "Shift",
                if cfg!(windows) { "Win" } else { "Super" },
            ]
        };
        let mut parts: Vec<String> = labels
            .into_iter()
            .enumerate()
            .filter(|(i, _)| self.modifiers & (1 << i) != 0)
            .map(|(_, label)| label.to_owned())
            .collect();
        parts.push(if self.primary == b' ' {
            "空格".into()
        } else {
            self.primary().to_string()
        });
        parts
    }

    pub fn label(self) -> String {
        self.display_parts()
            .join(if cfg!(target_os = "macos") { "" } else { "+" })
    }

    /// Preserve the six historical single-letter values byte for byte. All
    /// other combinations have one canonical ASCII encoding, including space.
    pub fn encode(self) -> String {
        if self.modifiers == Self::CTRL | Self::ALT && Self::LEGACY.contains(&self.primary) {
            self.primary().to_string()
        } else {
            format!("{:X}:{:02X}", self.modifiers, self.primary)
        }
    }

    pub fn decode(encoded: &str) -> Option<Self> {
        if let [key] = encoded.as_bytes() {
            return Self::LEGACY.contains(key).then(|| Self::legacy(*key));
        }
        if encoded.len() != 4 || !encoded.is_ascii() || encoded.as_bytes()[1] != b':' {
            return None;
        }
        let m = u8::from_str_radix(&encoded[..1], 16).ok()?;
        let primary = u8::from_str_radix(&encoded[2..], 16).ok()?;
        let key = Self::portable(m, char::from(primary)).ok()?;
        (key.encode() == encoded).then_some(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_bindings_keep_their_meaning_while_the_fresh_default_changes() {
        for (old, encoded) in [
            (Key::V, "V"),
            (Key::B, "B"),
            (Key::K, "K"),
            (Key::J, "J"),
            (Key::H, "H"),
            (Key::Y, "Y"),
        ] {
            assert_eq!(old.modifiers(), Key::CTRL | Key::ALT);
            assert_eq!(Key::decode(encoded), Some(old));
            assert_eq!(old.encode(), encoded);
            assert_eq!(Key::new(Key::CTRL | Key::ALT, old.primary()), Ok(old));
        }
        let fresh = Key::DEFAULT_PANEL;
        if cfg!(any(target_os = "macos", windows)) {
            assert_eq!(fresh, Key::new(Key::ALT, 'v').unwrap());
            assert_ne!(fresh, Key::V);
            assert_eq!(fresh.encode(), "2:56");
            assert_eq!(
                fresh.label(),
                if cfg!(target_os = "macos") {
                    "⌥V"
                } else {
                    "Alt+V"
                }
            );
        } else {
            assert_eq!(fresh, Key::V);
        }
    }

    #[test]
    fn every_recordable_chord_has_a_unique_and_reversible_storage_value() {
        let mut values = std::collections::BTreeSet::new();
        for &primary in Key::PRIMARY {
            let mut supported = false;
            for mask in 1..=15 {
                if let Ok(key) = Key::new(mask, char::from(primary)) {
                    supported = true;
                    assert_eq!(key.primary(), char::from(primary));
                    assert_eq!(key.modifiers(), mask);
                    assert!(values.insert(key.encode()));
                    assert_eq!(Key::decode(&key.encode()), Some(key));
                    assert_eq!(key.registration(), Ok(key));
                }
            }
            assert!(supported);
        }
        for bad in [
            "", "A", "v", "B ", "2:76", "3:56", "0:56", "4:56", "a:41", "2:00", "2:FF", "2:中",
            "vx:5", "2:56\0",
        ] {
            assert!(Key::decode(bad).is_none());
        }
    }

    #[test]
    fn typing_and_native_paste_are_never_global_bindings() {
        for mask in [0, Key::SHIFT, Key::CTRL | 16] {
            assert!(Key::new(mask, 'f').is_err());
        }
        for mask in [Key::CTRL, Key::CMD] {
            for key in ['v', 'C', 'x', ' ', '\t'] {
                assert!(Key::new(mask, key).is_err());
            }
        }
        let shift = Key::new(Key::CTRL | Key::SHIFT, 'v').unwrap();
        assert_eq!(shift.primary(), 'V');
        assert!(Key::new(Key::ALT, '/').is_ok());
        assert!(Key::new(Key::ALT, '7').is_ok());
        assert!(Key::new(Key::ALT, '√').is_err());
        // A Mac-created option-space value still decodes on Windows. There,
        // registration must reject it without corrupting the library.
        let space = Key::decode("2:20").unwrap();
        assert_eq!(space.registration().is_ok(), !cfg!(windows));
        assert_eq!(Key::new(Key::ALT, ' ').is_ok(), !cfg!(windows));
        let cmd = Key::decode("C:56").unwrap();
        assert_eq!(cmd.registration().is_ok(), !cfg!(windows));
        #[cfg(target_os = "macos")]
        {
            assert_eq!(cmd, Key::new(Key::CMD | Key::SHIFT, 'V').unwrap());
            assert_eq!(cmd.display_parts(), ["⇧", "⌘", "V"]);
            assert!(Key::new(Key::CMD, 'q').is_err());
            assert!(Key::new(Key::CTRL | Key::CMD, 'q').is_err());
        }
    }
}
