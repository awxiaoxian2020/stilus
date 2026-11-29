use std::cell::Cell;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguagePref {
    #[default]
    System,
    Chinese,
    English,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Chinese,
    English,
}

impl Language {
    pub fn from_locale(locale: &str) -> Self {
        let locale = locale.trim().to_ascii_lowercase();
        if locale.starts_with("zh") {
            Self::Chinese
        } else {
            Self::English
        }
    }
}

thread_local! {
    static CURRENT: Cell<Language> = const { Cell::new(Language::Chinese) };
}

pub fn resolve(pref: LanguagePref) -> Language {
    match pref {
        LanguagePref::Chinese => Language::Chinese,
        LanguagePref::English => Language::English,
        LanguagePref::System => sys_locale::get_locale()
            .filter(|locale| !locale.trim().is_empty())
            .map(|locale| Language::from_locale(&locale))
            .unwrap_or_default(),
    }
}

pub fn set(language: Language) {
    CURRENT.with(|current| current.set(language));
}

pub fn current() -> Language {
    CURRENT.with(Cell::get)
}

pub fn pick(chinese: &'static str, english: &'static str) -> &'static str {
    match CURRENT.with(Cell::get) {
        Language::Chinese => chinese,
        Language::English => english,
    }
}

pub fn quantity(
    count: usize,
    chinese: &'static str,
    english_singular: &'static str,
    english_plural: &'static str,
) -> String {
    match CURRENT.with(Cell::get) {
        Language::Chinese => format!("{count} {chinese}"),
        Language::English => format!(
            "{count} {}",
            if count == 1 {
                english_singular
            } else {
                english_plural
            }
        ),
    }
}

pub fn pref_label(pref: LanguagePref) -> &'static str {
    match pref {
        LanguagePref::System => pick("跟随系统", "System"),
        LanguagePref::Chinese => "中文",
        LanguagePref::English => "English",
    }
}

#[macro_export]
macro_rules! tr {
    ($chinese:expr, $english:expr $(,)?) => {
        $crate::i18n::pick($chinese, $english)
    };
}

#[macro_export]
macro_rules! tf {
    ($chinese:expr, $english:expr $(, $arg:expr)* $(,)?) => {
        $crate::i18n::format_template(
            $crate::i18n::pick($chinese, $english),
            &[$(format!("{}", $arg)),*],
        )
    };
}

pub fn format_template(template: &str, args: &[String]) -> String {
    let mut result = String::with_capacity(template.len() + args.len() * 8);
    let mut rest = template;
    for arg in args {
        let Some(index) = rest.find("{}") else {
            break;
        };
        result.push_str(&rest[..index]);
        result.push_str(arg);
        rest = &rest[index + 2..];
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_chinese_locales() {
        for locale in ["zh", "zh-CN", "zh-Hans-CN", "zh_CN", "ZH-TW"] {
            assert_eq!(Language::from_locale(locale), Language::Chinese);
        }
    }

    #[test]
    fn falls_back_to_english_for_other_locales() {
        for locale in ["en-US", "ja-JP", "de-DE", ""] {
            assert_eq!(Language::from_locale(locale), Language::English);
        }
    }

    #[test]
    fn formats_placeholders_in_order() {
        let args = vec!["folder".to_owned(), "permission denied".to_owned()];
        assert_eq!(
            format_template("Could not open {}: {}", &args),
            "Could not open folder: permission denied"
        );
        assert_eq!(format_template("Saved", &[]), "Saved");
    }

    #[test]
    fn pluralizes_english_quantities() {
        set(Language::English);
        assert_eq!(quantity(1, "行", "line", "lines"), "1 line");
        assert_eq!(quantity(2, "行", "line", "lines"), "2 lines");
        set(Language::Chinese);
        assert_eq!(quantity(1, "行", "line", "lines"), "1 行");
    }

    #[test]
    fn language_preference_labels_are_stable() {
        set(Language::Chinese);
        assert_eq!(pref_label(LanguagePref::System), "跟随系统");
        assert_eq!(pref_label(LanguagePref::English), "English");
        set(Language::English);
        assert_eq!(pref_label(LanguagePref::System), "System");
        assert_eq!(pref_label(LanguagePref::Chinese), "中文");
        set(Language::Chinese);
    }
}
