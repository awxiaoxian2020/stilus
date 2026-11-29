#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod doc_style;
mod document;
mod drawio;
mod editor;
mod emphasis;
mod fonts;
mod format;
mod i18n;
mod keymap;
mod markdown;
mod math;
#[cfg(target_os = "macos")]
mod menu;
mod mermaid;
mod pdf;
mod table;
mod theme;
mod ui;
mod update;
mod word;
mod workspace;
mod zip_export;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    #[cfg(target_os = "macos")]
    app::observe_native_open_launch();
    let initial_path = parse_args();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Stilus")
        .with_inner_size([1200.0, 820.0])
        .with_min_inner_size([900.0, 580.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Stilus",
        options,
        Box::new(move |cc| Ok(Box::new(app::StilusApp::new(cc, initial_path)))),
    )
}

fn window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icons/stilus-256.png");
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

fn parse_args() -> Option<PathBuf> {
    for arg in std::env::args_os().skip(1) {
        let text = arg.to_string_lossy();
        if text == "--help" || text == "-h" {
            print_help();
            std::process::exit(0);
        }
        if text.starts_with("-psn_") {
            continue;
        }
        return Some(PathBuf::from(arg));
    }
    None
}

fn print_help() {
    match i18n::resolve(i18n::LanguagePref::System) {
        i18n::Language::Chinese => println!(
            "Stilus — 纯 Rust Markdown 编辑器\n\n用法：stilus [文件夹或 Markdown 文件]\n\n\
             传入文件夹：打开该文件夹作为工作区。\n\
             传入 Markdown 文件：打开其所在文件夹并载入该文件。\n\
             不传参数：打开默认工作区 ~/Documents/Stilus，并新建一个未命名文档。"
        ),
        i18n::Language::English => println!(
            "Stilus — a Markdown editor built in pure Rust\n\nUsage: stilus [folder or Markdown file]\n\n\
             Folder: open it as the workspace.\n\
             Markdown file: open its folder and load the file.\n\
             No argument: open the default workspace (~/Documents/Stilus) with a new untitled document."
        ),
    }
}
