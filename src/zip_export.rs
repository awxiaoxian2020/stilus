use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::word::ZipWriter;

const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

pub enum ZipExportOutcome {
    NoImages,
    Ready {
        bytes: Vec<u8>,
        images: usize,
        skipped: usize,
    },
}

pub struct LocalImage {
    pub file: PathBuf,
    pub dests: Vec<String>,
}

pub fn build_export_zip(
    markdown: &str,
    doc_path: Option<&Path>,
    title: &str,
) -> Result<ZipExportOutcome, String> {
    let doc_dir = doc_path
        .and_then(|path| path.parent())
        .map(Path::to_path_buf);
    let images = collect_local_images(markdown, doc_dir.as_deref());
    if images.is_empty() {
        return Ok(ZipExportOutcome::NoImages);
    }

    let mut mapping = HashMap::new();
    let mut zip = ZipWriter::default();
    let mut copied = 0usize;
    let mut skipped = 0usize;
    let mut total_bytes = 0u64;

    for image in &images {
        let extension = image
            .file
            .extension()
            .and_then(|extension| extension.to_str())
            .filter(|extension| {
                !extension.is_empty()
                    && extension.len() <= 8
                    && extension.chars().all(|ch| ch.is_ascii_alphanumeric())
            })
            .map(|extension| extension.to_ascii_lowercase());
        let name = match extension {
            Some(extension) => format!("assets/image-{}.{extension}", copied + 1),
            None => format!("assets/image-{}", copied + 1),
        };
        let Ok(bytes) = std::fs::read(&image.file) else {
            skipped += 1;
            continue;
        };
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            skipped += 1;
            continue;
        }
        total_bytes += bytes.len() as u64;
        if total_bytes > MAX_TOTAL_BYTES {
            return Err(crate::tr!(
                "图片总大小超过限制，已取消导出 ZIP",
                "Images exceed the size limit; ZIP export cancelled"
            )
            .to_owned());
        }
        zip.add(&name, &bytes);
        copied += 1;
        for dest in &image.dests {
            mapping.insert(dest.clone(), name.clone());
        }
    }

    if copied == 0 {
        return Err(crate::tr!(
            "无法读取文档中的本地图片，已取消导出 ZIP",
            "None of the document's local images could be read; ZIP export cancelled"
        )
        .to_owned());
    }

    let rewritten = rewrite_image_links(markdown, &mapping);
    zip.add(&export_file_name(doc_path, title), rewritten.as_bytes());
    Ok(ZipExportOutcome::Ready {
        bytes: zip.finish(),
        images: copied,
        skipped,
    })
}

pub fn collect_local_images(markdown: &str, doc_dir: Option<&Path>) -> Vec<LocalImage> {
    let mut images: Vec<LocalImage> = Vec::new();
    let mut by_key: HashMap<PathBuf, usize> = HashMap::new();
    for (dest, _) in image_links(markdown) {
        let Some(file) = resolve_local_image(&dest, doc_dir) else {
            continue;
        };
        let key = std::fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
        match by_key.get(&key) {
            Some(&index) => {
                let dests = &mut images[index].dests;
                if !dests.iter().any(|existing| existing == &dest) {
                    dests.push(dest);
                }
            }
            None => {
                by_key.insert(key, images.len());
                images.push(LocalImage {
                    file,
                    dests: vec![dest],
                });
            }
        }
    }
    images
}

fn resolve_local_image(dest: &str, doc_dir: Option<&Path>) -> Option<PathBuf> {
    let dest = dest.trim();
    if dest.is_empty()
        || dest.starts_with("http://")
        || dest.starts_with("https://")
        || dest.starts_with("data:")
        || dest.starts_with("mailto:")
        || dest.starts_with('#')
    {
        return None;
    }
    let decoded = dest.replace("%20", " ");
    let path = PathBuf::from(decoded);
    let candidate = if path.is_absolute() {
        path
    } else {
        doc_dir?.join(path)
    };
    candidate.is_file().then_some(candidate)
}

fn export_file_name(doc_path: Option<&Path>, title: &str) -> String {
    if let Some(name) = doc_path
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
    {
        return name.to_owned();
    }
    let title = title.trim().replace(['/', '\\'], "-");
    let title = if title.is_empty() {
        crate::tr!("未命名", "Untitled").to_owned()
    } else {
        title
    };
    if title.to_ascii_lowercase().ends_with(".md") {
        title
    } else {
        format!("{title}.md")
    }
}

fn rewrite_image_links(markdown: &str, mapping: &HashMap<String, String>) -> String {
    let links = image_links(markdown);
    let mut out = String::with_capacity(markdown.len());
    let mut cursor = 0usize;
    for (dest, range) in links {
        if range.start < cursor {
            continue;
        }
        let Some(replacement) = mapping.get(&dest) else {
            continue;
        };
        out.push_str(&markdown[cursor..range.start]);
        out.push_str(replacement);
        cursor = range.end;
    }
    out.push_str(&markdown[cursor..]);
    out
}

fn image_links(markdown: &str) -> Vec<(String, Range<usize>)> {
    let mut links = Vec::new();
    let mut fence: Option<&str> = None;
    let mut offset = 0usize;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if let Some(marker) = marker {
            if fence == Some(marker) {
                fence = None;
            } else if fence.is_none() {
                fence = Some(marker);
            }
            offset += line.len();
            continue;
        }
        if fence.is_some() {
            offset += line.len();
            continue;
        }
        scan_line_images(line, offset, &mut links);
        offset += line.len();
    }
    links
}

fn scan_line_images(line: &str, base: usize, links: &mut Vec<(String, Range<usize>)>) {
    let mut index = 0usize;
    while index < line.len() {
        let rest = &line[index..];
        if rest.starts_with('`') {
            let run = rest.bytes().take_while(|byte| *byte == b'`').count();
            if let Some(close) = rest[run..].find(&rest[..run]) {
                index += run + close + run;
            } else {
                index += run;
            }
            continue;
        }
        if let Some(after) = rest.strip_prefix("![") {
            if let Some((dest, start, end)) = parse_image_dest(after) {
                let dest_start = base + index + 2 + start;
                let dest_end = base + index + 2 + end;
                links.push((dest.to_owned(), dest_start..dest_end));
                index += 2 + end;
                continue;
            }
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        index += ch.len_utf8();
    }
}

fn parse_image_dest(input: &str) -> Option<(&str, usize, usize)> {
    let close = input.find("](")?;
    let mut position = close + 2;
    let bytes = input.as_bytes();
    while position < input.len() && matches!(bytes[position], b' ' | b'\t') {
        position += 1;
    }
    if position >= input.len() {
        return None;
    }
    if bytes[position] == b'<' {
        let start = position + 1;
        let end = start + input[start..].find('>')?;
        let dest = &input[start..end];
        return (!dest.is_empty() && end + 1 <= input.len()).then_some((dest, position, end + 1));
    }
    let start = position;
    let mut end = input.len();
    for (offset, ch) in input[start..].char_indices() {
        if ch.is_whitespace() || ch == ')' {
            end = start + offset;
            break;
        }
    }
    (end > start).then_some((&input[start..end], start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("stilus-zip-{name}-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&root).expect("create temp root");
        root
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, bytes).expect("write fixture");
    }

    #[test]
    fn rewrite_touches_only_image_destinations() {
        let mut mapping = HashMap::new();
        mapping.insert("img/a.png".to_owned(), "assets/image-1.png".to_owned());
        mapping.insert("img/a b.png".to_owned(), "assets/image-2.png".to_owned());
        let markdown = "![](img/a.png \"标题\")\n\n![x](<img/a b.png>)\n\n`![](img/a.png)`\n\n```\n![](img/a.png)\n```\n";
        let rewritten = rewrite_image_links(markdown, &mapping);

        assert!(rewritten.contains("![](assets/image-1.png \"标题\")"));

        assert!(rewritten.contains("![x](assets/image-2.png)"));
        assert!(rewritten.contains("`![](img/a.png)`"));
        assert!(rewritten.contains("```\n![](img/a.png)\n```"));
    }

    #[test]
    fn collects_unique_local_images_only() {
        let root = temp_root("collect");
        write_file(&root.join("a.png"), b"PNG");
        write_file(&root.join("sub/b.jpg"), b"JPG");
        let absolute = root.join("sub/b.jpg");

        let markdown = format!(
            "![a](a.png)\n\n![again](./a.png)\n\n![b](sub/b.jpg)\n\n![abs]({})\n\n![r](https://example.com/x.png)\n\n![d](data:image/png;base64,AAAA)\n\n![missing](missing.png)\n\n`![c](a.png)`\n",
            absolute.display()
        );
        let images = collect_local_images(&markdown, Some(&root));

        assert_eq!(images.len(), 2);
        assert_eq!(images[0].dests.len(), 2);
        assert!(images[0].dests.contains(&"a.png".to_owned()));
        assert!(images[0].dests.contains(&"./a.png".to_owned()));
        assert!(images[1]
            .dests
            .iter()
            .any(|dest| dest.contains("sub/b.jpg")));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn builds_zip_with_rewritten_markdown_and_assets() {
        let root = temp_root("build");
        write_file(&root.join("a.png"), b"PNGDATA");
        write_file(&root.join("sub/b.jpg"), b"JPGDATA");
        let doc_path = root.join("note.md");
        let markdown = "![a](a.png)\n\n![b](sub/b.jpg)\n\n![r](https://example.com/y.png)\n";

        let outcome = build_export_zip(markdown, Some(&doc_path), "note").expect("build zip");
        match outcome {
            ZipExportOutcome::Ready {
                bytes,
                images,
                skipped,
            } => {
                assert_eq!(images, 2);
                assert_eq!(skipped, 0);
                assert!(bytes.starts_with(b"PK\x03\x04"));
                let text = String::from_utf8_lossy(&bytes);
                assert!(text.contains("note.md"));
                assert!(text.contains("assets/image-1.png"));
                assert!(text.contains("assets/image-2.jpg"));
                assert!(text.contains("![a](assets/image-1.png)"));
                assert!(text.contains("![b](assets/image-2.jpg)"));
                assert!(text.contains("https://example.com/y.png"));
            }
            ZipExportOutcome::NoImages => panic!("expected images"),
        }

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn reports_no_images_for_remote_and_missing_only() {
        let root = temp_root("none");
        let markdown = "![r](https://example.com/x.png)\n\n![m](missing.png)\n";
        let outcome =
            build_export_zip(markdown, Some(&root.join("note.md")), "note").expect("build");
        assert!(matches!(outcome, ZipExportOutcome::NoImages));

        std::fs::remove_dir_all(&root).ok();
    }
}
