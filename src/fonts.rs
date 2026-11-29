use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use eframe::egui;
use egui::{FontData, FontDefinitions, FontFamily, FontTweak};

const STRONG_FAMILY_NAME: &str = "stilus-strong";
const DOCUMENT_FAMILY_NAME: &str = "stilus-document";
const DOCUMENT_STRONG_FAMILY_NAME: &str = "stilus-document-strong";

pub fn strong_family() -> FontFamily {
    FontFamily::Name(STRONG_FAMILY_NAME.into())
}

pub fn document_family() -> FontFamily {
    FontFamily::Name(DOCUMENT_FAMILY_NAME.into())
}

pub fn document_strong_family() -> FontFamily {
    FontFamily::Name(DOCUMENT_STRONG_FAMILY_NAME.into())
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

fn definitions() -> FontDefinitions {
    system_definitions()
}

#[derive(Clone, Copy)]
pub(crate) struct FontFace {
    pub(crate) bytes: &'static [u8],
    pub(crate) index: u32,
}

pub(crate) struct ExportFaces {
    pub(crate) sans: FontFace,
    pub(crate) sans_bold: FontFace,
    pub(crate) mono: FontFace,
}

pub(crate) fn export_faces() -> Option<ExportFaces> {
    let faces = system_faces();
    let sans = faces.cjk.or(faces.latin)?;
    let sans_bold = faces.cjk_bold.or(faces.latin_bold).unwrap_or(sans);
    let mono = faces.mono.or(faces.cjk).unwrap_or(sans);
    Some(ExportFaces {
        sans,
        sans_bold,
        mono,
    })
}

struct SystemFaces {
    latin: Option<FontFace>,
    latin_bold: Option<FontFace>,
    cjk: Option<FontFace>,
    cjk_bold: Option<FontFace>,
    mono: Option<FontFace>,
}

fn system_faces() -> &'static SystemFaces {
    static FACES: OnceLock<SystemFaces> = OnceLock::new();
    FACES.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut files = HashMap::new();
        let latin = load_system_face(
            &db,
            &mut files,
            latin_families(),
            Some(fontdb::Family::SansSerif),
            fontdb::Weight::NORMAL,
        );
        let latin_bold = load_system_face(
            &db,
            &mut files,
            latin_families(),
            Some(fontdb::Family::SansSerif),
            fontdb::Weight::BOLD,
        );
        let cjk = load_system_face(
            &db,
            &mut files,
            cjk_families(),
            None,
            fontdb::Weight::NORMAL,
        );
        let cjk_bold =
            load_system_face(&db, &mut files, cjk_families(), None, fontdb::Weight::BOLD);
        let mono = load_system_face(
            &db,
            &mut files,
            mono_families(),
            Some(fontdb::Family::Monospace),
            fontdb::Weight::NORMAL,
        );

        if cjk.is_none() {
            eprintln!(
                "Stilus: no system CJK font was found; Chinese text may not render correctly"
            );
        }

        SystemFaces {
            latin,
            latin_bold,
            cjk,
            cjk_bold,
            mono,
        }
    })
}

type FaceFiles = HashMap<PathBuf, &'static [u8]>;

fn load_system_face(
    db: &fontdb::Database,
    files: &mut FaceFiles,
    families: &[&str],
    fallback: Option<fontdb::Family<'static>>,
    weight: fontdb::Weight,
) -> Option<FontFace> {
    let mut names: Vec<fontdb::Family<'_>> = families
        .iter()
        .map(|name| fontdb::Family::Name(name))
        .collect();
    if let Some(fallback) = fallback {
        names.push(fallback);
    }
    let id = db.query(&fontdb::Query {
        families: &names,
        weight,
        stretch: fontdb::Stretch::Normal,
        style: fontdb::Style::Normal,
    })?;
    let (source, index) = db.face_source(id)?;
    let path = match &source {
        fontdb::Source::File(path) => Some(path.clone()),
        _ => None,
    };
    let bytes = if let Some(path) = path {
        if let Some(bytes) = files.get(&path) {
            *bytes
        } else {
            let bytes = std::fs::read(&path).ok()?;
            let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
            files.insert(path, bytes);
            bytes
        }
    } else {
        db.with_face_data(id, |data, _| {
            Box::leak(data.to_vec().into_boxed_slice()) as &'static [u8]
        })?
    };
    Some(FontFace { bytes, index })
}

fn system_definitions() -> FontDefinitions {
    let faces = system_faces();
    let mut fonts = FontDefinitions::default();

    insert_system_face(&mut fonts, "stilus-latin", faces.latin, None);
    insert_system_face(&mut fonts, "stilus-latin-strong", faces.latin_bold, None);
    insert_system_face(&mut fonts, "stilus-cjk", faces.cjk, None);
    insert_system_face(
        &mut fonts,
        "stilus-cjk-mono",
        faces.cjk,
        Some(mono_cjk_tweak()),
    );
    insert_system_face(&mut fonts, "stilus-cjk-strong", faces.cjk_bold, None);
    insert_system_face(&mut fonts, "stilus-code", faces.mono, None);

    let mut proportional = Vec::new();
    push_name(&mut proportional, faces.latin, "stilus-latin");
    push_name(&mut proportional, faces.cjk, "stilus-cjk");
    prepend_family(&mut fonts, FontFamily::Proportional, &proportional);

    let mut monospace = Vec::new();
    push_name(&mut monospace, faces.mono, "stilus-code");
    push_name(&mut monospace, faces.cjk, "stilus-cjk-mono");
    prepend_family(&mut fonts, FontFamily::Monospace, &monospace);

    let mut strong = Vec::new();
    push_name(&mut strong, faces.latin_bold, "stilus-latin-strong");
    push_name(&mut strong, faces.cjk_bold, "stilus-cjk-strong");
    push_name(&mut strong, faces.latin, "stilus-latin");
    push_name(&mut strong, faces.cjk, "stilus-cjk");
    extend_from_family(&fonts, FontFamily::Proportional, &mut strong);
    fonts.families.insert(strong_family(), strong);

    let mut document = Vec::new();
    push_name(&mut document, faces.cjk, "stilus-cjk");
    push_name(&mut document, faces.latin, "stilus-latin");
    extend_from_family(&fonts, FontFamily::Proportional, &mut document);
    fonts.families.insert(document_family(), document);

    let mut document_strong = Vec::new();
    push_name(&mut document_strong, faces.cjk_bold, "stilus-cjk-strong");
    push_name(
        &mut document_strong,
        faces.latin_bold,
        "stilus-latin-strong",
    );
    push_name(&mut document_strong, faces.cjk, "stilus-cjk");
    push_name(&mut document_strong, faces.latin, "stilus-latin");
    extend_from_family(&fonts, FontFamily::Proportional, &mut document_strong);
    fonts
        .families
        .insert(document_strong_family(), document_strong);

    fonts
}

fn insert_system_face(
    fonts: &mut FontDefinitions,
    name: &str,
    face: Option<FontFace>,
    tweak: Option<FontTweak>,
) {
    let Some(face) = face else {
        return;
    };
    let mut data = FontData::from_static(face.bytes);
    data.index = face.index;
    if let Some(tweak) = tweak {
        data.tweak = tweak;
    }
    fonts.font_data.insert(name.to_owned(), Arc::new(data));
}

fn push_name(names: &mut Vec<String>, face: Option<FontFace>, name: &str) {
    if face.is_some() && !names.iter().any(|existing| existing == name) {
        names.push(name.to_owned());
    }
}

fn prepend_family(fonts: &mut FontDefinitions, family: FontFamily, names: &[String]) {
    let existing = fonts.families.remove(&family).unwrap_or_default();
    let mut merged = Vec::with_capacity(names.len() + existing.len());
    for name in names {
        if !merged.contains(name) {
            merged.push(name.clone());
        }
    }
    for name in existing {
        if !merged.contains(&name) {
            merged.push(name);
        }
    }
    fonts.families.insert(family, merged);
}

fn extend_from_family(fonts: &FontDefinitions, family: FontFamily, names: &mut Vec<String>) {
    if let Some(fallbacks) = fonts.families.get(&family) {
        for name in fallbacks {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
}

fn mono_cjk_tweak() -> FontTweak {
    FontTweak {
        y_offset_factor: -0.07,
        ..Default::default()
    }
}

#[cfg(target_os = "macos")]
fn latin_families() -> &'static [&'static str] {
    &[
        "SF Pro Text",
        "SF Pro",
        "Inter",
        "Helvetica Neue",
        "Helvetica",
        "Arial",
    ]
}

#[cfg(target_os = "macos")]
fn cjk_families() -> &'static [&'static str] {
    &[
        "PingFang SC",
        "Hiragino Sans GB",
        "Heiti SC",
        "STHeiti",
        "Noto Sans CJK SC",
        "Noto Sans SC",
        "Source Han Sans SC",
        "Source Han Sans CN",
        "HarmonyOS Sans SC",
        "MiSans",
        "LXGW WenKai",
        "Microsoft YaHei",
        "Songti SC",
        "STSong",
    ]
}

#[cfg(target_os = "macos")]
fn mono_families() -> &'static [&'static str] {
    &[
        "SF Mono",
        "Menlo",
        "JetBrains Mono",
        "Monaco",
        "Cascadia Mono",
        "Fira Code",
        "Source Code Pro",
        "Courier New",
    ]
}

#[cfg(target_os = "windows")]
fn latin_families() -> &'static [&'static str] {
    &["Segoe UI", "Inter", "Calibri", "Arial", "Tahoma", "Verdana"]
}

#[cfg(target_os = "windows")]
fn cjk_families() -> &'static [&'static str] {
    &[
        "Microsoft YaHei UI",
        "Microsoft YaHei",
        "HarmonyOS Sans SC",
        "MiSans",
        "Noto Sans CJK SC",
        "Noto Sans SC",
        "Source Han Sans SC",
        "Source Han Sans CN",
        "DengXian",
        "LXGW WenKai",
        "SimHei",
        "SimSun",
        "NSimSun",
        "FangSong",
        "KaiTi",
    ]
}

#[cfg(target_os = "windows")]
fn mono_families() -> &'static [&'static str] {
    &[
        "Cascadia Mono",
        "Cascadia Code",
        "JetBrains Mono",
        "Consolas",
        "Fira Code",
        "Source Code Pro",
        "Courier New",
    ]
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn latin_families() -> &'static [&'static str] {
    &[
        "Inter",
        "Noto Sans",
        "Ubuntu",
        "Cantarell",
        "Roboto",
        "DejaVu Sans",
        "Liberation Sans",
        "FreeSans",
        "Arial",
    ]
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn cjk_families() -> &'static [&'static str] {
    &[
        "Noto Sans CJK SC",
        "Noto Sans SC",
        "Source Han Sans SC",
        "Source Han Sans CN",
        "HarmonyOS Sans SC",
        "MiSans",
        "PingFang SC",
        "Microsoft YaHei",
        "WenQuanYi Micro Hei",
        "WenQuanYi Zen Hei",
        "LXGW WenKai",
        "Sarasa Gothic SC",
        "Sarasa UI SC",
        "Droid Sans Fallback",
        "AR PL UKai CN",
        "AR PL UMing CN",
        "Noto Serif CJK SC",
        "Noto Serif SC",
        "Source Han Serif SC",
        "Source Han Serif CN",
    ]
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn mono_families() -> &'static [&'static str] {
    &[
        "JetBrains Mono",
        "Cascadia Mono",
        "Fira Code",
        "Source Code Pro",
        "Ubuntu Mono",
        "Noto Sans Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Hack",
        "Inconsolata",
        "FreeMono",
        "Courier New",
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_font_candidates_are_non_empty() {
        assert!(!latin_families().is_empty());
        assert!(!cjk_families().is_empty());
        assert!(!mono_families().is_empty());
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn system_definitions_include_cjk_and_monospace_fallbacks() {
        let fonts = system_definitions();
        assert!(fonts.font_data.contains_key("stilus-cjk"));
        assert!(fonts.font_data.contains_key("stilus-cjk-mono"));
        assert!(fonts.font_data.contains_key("stilus-code"));

        let monospace = fonts
            .families
            .get(&FontFamily::Monospace)
            .expect("monospace family");
        assert!(monospace.iter().any(|name| name == "stilus-code"));
        assert!(monospace.iter().any(|name| name == "stilus-cjk-mono"));

        let lifted = fonts
            .font_data
            .get("stilus-cjk-mono")
            .expect("mono cjk font");
        assert!(lifted.tweak.y_offset_factor < 0.0);

        let document = fonts
            .families
            .get(&document_family())
            .expect("document family");
        assert_eq!(document.first().map(String::as_str), Some("stilus-cjk"));
    }
}
