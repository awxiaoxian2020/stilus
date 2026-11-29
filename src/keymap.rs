use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

macro_rules! key_names {
    ($( $variant:ident => $egui:ident; )*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum KeyName {
            $( $variant, )*
        }

        impl KeyName {
            pub fn to_egui(self) -> egui::Key {
                match self {
                    $( Self::$variant => egui::Key::$egui, )*
                }
            }

            pub fn from_egui(key: egui::Key) -> Option<Self> {
                match key {
                    $( egui::Key::$egui => Some(Self::$variant), )*
                    _ => None,
                }
            }
        }
    };
}

key_names! {
    A => A; B => B; C => C; D => D; E => E; F => F;
    G => G; H => H; I => I; J => J; K => K; L => L;
    M => M; N => N; O => O; P => P; Q => Q; R => R;
    S => S; T => T; U => U; V => V; W => W; X => X;
    Y => Y; Z => Z;
    Num0 => Num0; Num1 => Num1; Num2 => Num2; Num3 => Num3;
    Num4 => Num4; Num5 => Num5; Num6 => Num6; Num7 => Num7;
    Num8 => Num8; Num9 => Num9;
    Slash => Slash; Backslash => Backslash; Comma => Comma;
    Period => Period; Semicolon => Semicolon; Quote => Quote;
    OpenBracket => OpenBracket; CloseBracket => CloseBracket;
    Backtick => Backtick; Minus => Minus; Equals => Equals;
    Space => Space;
    F1 => F1; F2 => F2; F3 => F3; F4 => F4; F5 => F5;
    F6 => F6; F7 => F7; F8 => F8; F9 => F9; F10 => F10;
    F11 => F11; F12 => F12;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum KeyAction {
    Save,
    SaveAs,
    OpenFolder,
    NewFile,
    Find,
    Replace,
    ExportPdf,
    ToggleSidebar,
    ToggleMode,
    Quit,
}

impl KeyAction {
    pub const ALL: [Self; 10] = [
        Self::Save,
        Self::SaveAs,
        Self::OpenFolder,
        Self::NewFile,
        Self::Find,
        Self::Replace,
        Self::ExportPdf,
        Self::ToggleSidebar,
        Self::ToggleMode,
        Self::Quit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Save => crate::tr!("保存", "Save"),
            Self::SaveAs => crate::tr!("另存为", "Save As"),
            Self::OpenFolder => crate::tr!("打开文件夹", "Open Folder"),
            Self::NewFile => crate::tr!("新建文件", "New File"),
            Self::Find => crate::tr!("查找", "Find"),
            Self::Replace => crate::tr!("查找与替换", "Find and Replace"),
            Self::ExportPdf => crate::tr!("导出 PDF", "Export PDF"),
            Self::ToggleSidebar => crate::tr!("显示/隐藏侧边栏", "Show/Hide Sidebar"),
            Self::ToggleMode => crate::tr!("切换源码视图", "Toggle Source View"),
            Self::Quit => crate::tr!("退出", "Quit"),
        }
    }

    pub fn default_binding(self) -> Option<KeyBinding> {
        match self {
            Self::Save => Some(KeyBinding::command(KeyName::S)),
            Self::SaveAs => Some(KeyBinding::command(KeyName::S).with_shift()),
            Self::OpenFolder => Some(KeyBinding::command(KeyName::O)),
            Self::NewFile => Some(KeyBinding::command(KeyName::N)),
            Self::Find => Some(KeyBinding::command(KeyName::F)),
            Self::Replace => {
                #[cfg(target_os = "macos")]
                {
                    Some(KeyBinding::command(KeyName::F).with_alt())
                }
                #[cfg(not(target_os = "macos"))]
                {
                    Some(KeyBinding::command(KeyName::H))
                }
            }
            Self::ExportPdf => Some(KeyBinding::command(KeyName::E).with_shift()),
            Self::ToggleSidebar => Some(KeyBinding::command(KeyName::L).with_shift()),
            Self::ToggleMode => Some(KeyBinding::command(KeyName::Slash)),
            Self::Quit => Some(KeyBinding::command(KeyName::Q)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyBinding {
    pub command: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: KeyName,
}

impl KeyBinding {
    pub fn command(key: KeyName) -> Self {
        Self {
            command: true,
            alt: false,
            shift: false,
            key,
        }
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn with_alt(mut self) -> Self {
        self.alt = true;
        self
    }

    pub fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }

    pub fn to_egui(self) -> egui::KeyboardShortcut {
        let mut modifiers = egui::Modifiers::NONE;
        if self.command {
            modifiers = modifiers | egui::Modifiers::COMMAND;
        }
        if self.alt {
            modifiers = modifiers | egui::Modifiers::ALT;
        }
        if self.shift {
            modifiers = modifiers | egui::Modifiers::SHIFT;
        }
        egui::KeyboardShortcut::new(modifiers, self.key.to_egui())
    }

    pub fn same_combo(self, other: Self) -> bool {
        self.command == other.command
            && self.alt == other.alt
            && self.shift == other.shift
            && self.key == other.key
    }

    /// Would shadow a built-in text editing shortcut (Ctrl/Cmd + C/X/V/Z/A/Y).
    pub fn is_reserved(self) -> bool {
        self.command
            && !self.alt
            && matches!(
                self.key,
                KeyName::C | KeyName::X | KeyName::V | KeyName::Z | KeyName::A | KeyName::Y
            )
    }

    pub fn display(self, ctx: &egui::Context) -> String {
        ctx.format_shortcut(&self.to_egui())
    }
}

#[derive(Clone, Debug)]
pub struct Keymap {
    bindings: BTreeMap<KeyAction, Option<KeyBinding>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Keymap {
    pub fn defaults() -> Self {
        let mut bindings = BTreeMap::new();
        for action in KeyAction::ALL {
            bindings.insert(action, action.default_binding());
        }
        Self { bindings }
    }

    pub fn get(&self, action: KeyAction) -> Option<KeyBinding> {
        self.bindings.get(&action).copied().flatten()
    }

    pub fn set(&mut self, action: KeyAction, binding: Option<KeyBinding>) {
        self.bindings.insert(action, binding);
    }

    pub fn reset(&mut self) {
        *self = Self::defaults();
    }

    pub fn conflict(&self, binding: KeyBinding, exclude: KeyAction) -> Option<KeyAction> {
        KeyAction::ALL.into_iter().find(|action| {
            *action != exclude
                && self
                    .get(*action)
                    .is_some_and(|current| current.same_combo(binding))
        })
    }

    pub fn to_persisted(&self) -> Vec<(KeyAction, Option<KeyBinding>)> {
        KeyAction::ALL
            .into_iter()
            .map(|action| (action, self.get(action)))
            .collect()
    }

    pub fn from_persisted(entries: &[(KeyAction, Option<KeyBinding>)]) -> Self {
        let mut keymap = Self::defaults();
        for (action, binding) in entries {
            keymap.bindings.insert(*action, *binding);
        }
        let mut seen: Vec<KeyBinding> = Vec::new();
        for action in KeyAction::ALL {
            let Some(binding) = keymap.get(action) else {
                continue;
            };
            if binding.is_reserved() || seen.iter().any(|other| other.same_combo(binding)) {
                keymap.bindings.insert(action, None);
            } else {
                seen.push(binding);
            }
        }
        keymap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_complete_and_conflict_free() {
        let keymap = Keymap::defaults();
        let mut seen: Vec<KeyBinding> = Vec::new();
        for action in KeyAction::ALL {
            let binding = keymap.get(action).expect("default binding");
            assert!(!binding.is_reserved());
            assert!(!seen.iter().any(|other| other.same_combo(binding)));
            seen.push(binding);
        }
    }

    #[test]
    fn detects_conflicts_across_actions() {
        let keymap = Keymap::defaults();
        let save = keymap.get(KeyAction::Save).expect("save binding");
        assert_eq!(
            keymap.conflict(save, KeyAction::SaveAs),
            Some(KeyAction::Save)
        );
        assert_eq!(keymap.conflict(save, KeyAction::Save), None);
    }

    #[test]
    fn reserved_combos_are_marked() {
        assert!(KeyBinding::command(KeyName::Z).is_reserved());
        assert!(KeyBinding::command(KeyName::V).with_shift().is_reserved());
        assert!(!KeyBinding::command(KeyName::F).is_reserved());
        assert!(!KeyBinding::command(KeyName::Z).with_alt().is_reserved());
    }

    #[test]
    fn persisted_roundtrip_keeps_overrides_and_clears_duplicates() {
        let mut keymap = Keymap::defaults();
        keymap.set(KeyAction::SaveAs, None);
        keymap.set(KeyAction::Find, Some(KeyBinding::command(KeyName::G)));
        let entries = keymap.to_persisted();
        let restored = Keymap::from_persisted(&entries);
        assert_eq!(restored.get(KeyAction::SaveAs), None);
        assert_eq!(
            restored.get(KeyAction::Find),
            Some(KeyBinding::command(KeyName::G))
        );

        let duplicated = vec![
            (KeyAction::Save, Some(KeyBinding::command(KeyName::G))),
            (KeyAction::Find, Some(KeyBinding::command(KeyName::G))),
        ];
        let restored = Keymap::from_persisted(&duplicated);
        assert!(restored.get(KeyAction::Save).is_some());
        assert_eq!(restored.get(KeyAction::Find), None);
    }

    #[test]
    fn shortcut_construction_matches_logical_modifiers() {
        let binding = KeyBinding::command(KeyName::S).with_shift();
        let shortcut = binding.to_egui();
        assert!(shortcut.modifiers.command);
        assert!(shortcut.modifiers.shift);
        assert!(!shortcut.modifiers.alt);
        assert_eq!(shortcut.logical_key, egui::Key::S);
    }
}
