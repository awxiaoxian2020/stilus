use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use eframe::egui;
use egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use egui::epaint::TextShape;
use egui::{
    pos2, vec2, Color32, CornerRadius, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};

use crate::fonts;
use crate::theme::Palette;

const MAX_XML_BYTES: usize = 2 * 1024 * 1024;
const MAX_INFLATED_BYTES: usize = 4 * 1024 * 1024;
const MAX_CELLS: usize = 3_000;
const CANVAS_PADDING: f32 = 10.0;
const DEFAULT_JETTY: f32 = 10.0;
const MARKER_SIZE: f32 = 6.0;

pub fn block_xml(source: &str) -> Option<String> {
    let trimmed = source.trim_start();
    if !(trimmed.starts_with("```") || trimmed.starts_with("~~~")) {
        return None;
    }
    let mut parser = Parser::new(source);
    let info = match parser.next()? {
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => info,
        _ => return None,
    };
    let lang = info.split_whitespace().next().unwrap_or("");
    if !lang.eq_ignore_ascii_case("drawio") && !lang.eq_ignore_ascii_case("draw.io") {
        return None;
    }
    let mut xml = String::new();
    for event in parser {
        if let Event::Text(text) = event {
            xml.push_str(&text);
        }
    }
    (!xml.trim().is_empty()).then(|| xml.trim_end().to_owned())
}

type ParsedDiagram = Arc<Result<Diagram, String>>;

#[derive(Default)]
pub struct DrawioCache {
    entries: Vec<(u64, String, ParsedDiagram)>,
}

impl DrawioCache {
    pub fn diagram(&mut self, xml: &str) -> ParsedDiagram {
        let hash = source_hash(xml);
        if let Some((_, _, diagram)) = self
            .entries
            .iter()
            .find(|(h, source, _)| *h == hash && source == xml)
        {
            return Arc::clone(diagram);
        }
        let parsed = Arc::new(parse(xml));
        if self.entries.len() >= 4 {
            self.entries.remove(0);
        }
        self.entries
            .push((hash, xml.to_owned(), Arc::clone(&parsed)));
        parsed
    }
}

fn source_hash(source: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

pub struct Diagram {
    cells: Vec<DrawCell>,
    bounds: Rect,
    background: Color32,
}

enum DrawCell {
    Vertex(Vertex),
    Edge(Edge),
}

struct Vertex {
    rect: Rect,
    style: Style,
    shape: ShapeKind,
    label: String,
}

struct Edge {
    points: Vec<Pos2>,
    style: Style,
    label: String,
    label_pos: Pos2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShapeKind {
    Rect,
    Ellipse,
    DoubleEllipse,
    Rhombus,
    Triangle,
    Hexagon,
    Cylinder,
    Cloud,
    Actor,
    Swimlane,
    Parallelogram,
    Document,
    Group,
    Text,
    Image,
    Line,
}

#[derive(Clone)]
struct Style {
    shape: String,
    fill: Option<Color32>,
    stroke: Option<Color32>,
    stroke_width: f32,
    dashed: bool,
    dash: Vec<f32>,
    fix_dash: bool,
    alpha: f32,
    fill_alpha: f32,
    stroke_alpha: f32,
    rounded: bool,
    arc_size: f32,
    absolute_arc_size: bool,
    font_color: Color32,
    font_size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    align: HAlign,
    valign: VAlign,
    spacing: f32,
    spacing_l: f32,
    spacing_t: f32,
    spacing_r: f32,
    spacing_b: f32,
    wrap: bool,
    html: bool,
    rotation: f32,
    direction: Direction,
    horizontal: bool,
    swimlane_start: f32,
    swimlane_fill: Option<Color32>,
    swimlane_line: bool,
    label_bg: Option<Color32>,
    route: EdgeRoute,
    curved: bool,
    exit: Option<Pos2>,
    entry: Option<Pos2>,
    start_marker: Marker,
    end_marker: Marker,
    start_marker_size: f32,
    end_marker_size: f32,
    jetty: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VAlign {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    East,
    West,
    North,
    South,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeRoute {
    Straight,
    Orthogonal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    None,
    Classic,
    Block,
    Open,
    Oval,
    Diamond,
}

struct Terminal {
    rect: Rect,
    shape: ShapeKind,
}

struct RawCell {
    id: String,
    parent: Option<String>,
    source: Option<String>,
    target: Option<String>,
    value: String,
    style: String,
    vertex: bool,
    edge: bool,
    visible: bool,
    geo: Option<RawGeometry>,
}

struct RawGeometry {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    relative: bool,
    offset: Vec2,
    source_point: Option<Pos2>,
    target_point: Option<Pos2>,
    points: Vec<Pos2>,
}

pub fn parse(xml: &str) -> Result<Diagram, String> {
    parse_document(xml, 0)
}

fn parse_document(xml: &str, depth: usize) -> Result<Diagram, String> {
    if depth > 2 {
        return Err("diagram nesting is too deep".to_owned());
    }
    let xml = xml.trim_start_matches('\u{feff}').trim();
    if xml.is_empty() {
        return Err("diagram is empty".to_owned());
    }
    if xml.len() > MAX_XML_BYTES {
        return Err("diagram XML is too large".to_owned());
    }
    let xml = zap_gremlins(xml);
    let doc =
        roxmltree::Document::parse(&xml).map_err(|err| format!("invalid diagram XML: {err}"))?;
    let root = doc.root_element();
    match root.tag_name().name() {
        "mxGraphModel" => build_model(root),
        "root" => build_model_root(root, Color32::WHITE),
        "mxfile" => {
            let page = root
                .children()
                .find(|node| node.is_element() && node.tag_name().name() == "diagram")
                .ok_or_else(|| "mxfile has no <diagram> page".to_owned())?;
            if let Some(model) = page
                .children()
                .find(|node| node.is_element() && node.tag_name().name() == "mxGraphModel")
            {
                return build_model(model);
            }
            let text = page.text().unwrap_or("").trim();
            if text.is_empty() {
                return Err("the first diagram page is empty".to_owned());
            }
            if text.starts_with('<') {
                return parse_document(text, depth + 1);
            }
            let inflated = inflate_diagram(text)?;
            parse_document(&inflated, depth + 1)
        }
        _ => {
            if let Some(model) = root
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "mxGraphModel")
            {
                build_model(model)
            } else {
                Err("no <mxGraphModel> found".to_owned())
            }
        }
    }
}

fn zap_gremlins(text: &str) -> String {
    text.chars()
        .filter(|ch| matches!(ch, '\n' | '\r' | '\t') || !ch.is_control())
        .collect()
}

fn inflate_diagram(data: &str) -> Result<String, String> {
    let bytes = base64_decode(data).ok_or_else(|| "invalid base64 payload".to_owned())?;
    let inflated = miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes, MAX_INFLATED_BYTES)
        .map_err(|err| format!("cannot inflate diagram: {:?}", err.status))?;
    let decoded = percent_decode(&inflated);
    Ok(String::from_utf8_lossy(&decoded).into_owned())
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn build_model(model: roxmltree::Node<'_, '_>) -> Result<Diagram, String> {
    let root = model
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "root")
        .ok_or_else(|| "mxGraphModel has no <root>".to_owned())?;
    let background = model
        .attribute("background")
        .and_then(parse_color)
        .unwrap_or(Color32::WHITE);
    build_model_root(root, background)
}

fn build_model_root(root: roxmltree::Node<'_, '_>, background: Color32) -> Result<Diagram, String> {
    let mut raw_cells = Vec::new();
    for node in root.children().filter(|node| node.is_element()) {
        if let Some(cell) = parse_cell(node) {
            raw_cells.push(cell);
            if raw_cells.len() > MAX_CELLS {
                return Err("diagram has too many cells".to_owned());
            }
        }
    }
    if raw_cells.is_empty() {
        return Err("diagram has no cells".to_owned());
    }

    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (index, cell) in raw_cells.iter().enumerate() {
        by_id.entry(cell.id.clone()).or_insert(index);
    }
    let mut origins: HashMap<String, Vec2> = HashMap::new();
    let mut hidden: HashMap<String, bool> = HashMap::new();
    for index in 0..raw_cells.len() {
        let id = raw_cells[index].id.clone();
        origin_of(&id, &raw_cells, &by_id, &mut origins, 0);
        is_hidden(&id, &raw_cells, &by_id, &mut hidden, 0);
    }

    let parent_is_edge = |cell: &RawCell| {
        cell.parent
            .as_deref()
            .and_then(|parent| by_id.get(parent))
            .map(|index| raw_cells[*index].edge)
            .unwrap_or(false)
    };

    let mut terminals: HashMap<String, Terminal> = HashMap::new();
    for (index, cell) in raw_cells.iter().enumerate() {
        if !cell.vertex
            || is_hidden_at(index, &raw_cells, &by_id, &mut hidden)
            || parent_is_edge(cell)
        {
            continue;
        }
        let Some(geo) = cell.geo.as_ref() else {
            continue;
        };
        let style = resolve_style(&cell.style, false);
        let rect = Rect::from_min_size(
            origins
                .get(&cell.id)
                .copied()
                .unwrap_or(Vec2::ZERO)
                .to_pos2(),
            vec2(geo.width.max(0.0), geo.height.max(0.0)),
        );
        terminals.insert(
            cell.id.clone(),
            Terminal {
                rect,
                shape: shape_kind(&style.shape),
            },
        );
    }

    let mut cells = Vec::new();
    let mut bounds: Option<Rect> = None;
    for (index, cell) in raw_cells.iter().enumerate() {
        if is_hidden_at(index, &raw_cells, &by_id, &mut hidden) {
            continue;
        }
        if cell.vertex {
            if parent_is_edge(cell) {
                continue;
            }
            let Some(geo) = cell.geo.as_ref() else {
                continue;
            };
            if geo.width <= 0.0 && geo.height <= 0.0 {
                continue;
            }
            let style = resolve_style(&cell.style, false);
            let kind = shape_kind(&style.shape);
            let origin = origins.get(&cell.id).copied().unwrap_or(Vec2::ZERO);
            let rect = Rect::from_min_size(
                origin.to_pos2(),
                vec2(geo.width.max(0.0), geo.height.max(0.0)),
            );
            bounds = Some(union_rect(bounds, rect.expand(2.0)));
            if kind == ShapeKind::Group {
                continue;
            }
            cells.push(DrawCell::Vertex(Vertex {
                rect,
                label: label_text(&cell.value, &style),
                style,
                shape: kind,
            }));
        } else if cell.edge {
            let style = resolve_style(&cell.style, true);
            let origin = origins.get(&cell.id).copied().unwrap_or(Vec2::ZERO);
            let Some(points) = route_edge(cell, &style, origin, &terminals) else {
                continue;
            };
            let label_pos = edge_label_position(cell, &points);
            for point in &points {
                bounds = Some(union_rect(bounds, Rect::from_min_size(*point, Vec2::ZERO)));
            }
            cells.push(DrawCell::Edge(Edge {
                points,
                label: label_text(&cell.value, &style),
                style,
                label_pos,
            }));
        }
    }

    let Some(bounds) = bounds else {
        return Err("diagram has no visible cells".to_owned());
    };
    let bounds = Rect::from_min_max(bounds.min - vec2(10.0, 10.0), bounds.max + vec2(10.0, 10.0));
    Ok(Diagram {
        cells,
        bounds,
        background,
    })
}

fn parse_cell(node: roxmltree::Node<'_, '_>) -> Option<RawCell> {
    let name = node.tag_name().name();
    let (wrapper, cell) = match name {
        "mxCell" => (None, node),
        "UserObject" | "object" => (
            Some(node),
            node.children()
                .find(|child| child.is_element() && child.tag_name().name() == "mxCell")?,
        ),
        _ => return None,
    };
    let id = wrapper
        .and_then(|node| node.attribute("id"))
        .or_else(|| cell.attribute("id"))?
        .to_owned();
    let value = wrapper
        .and_then(|node| node.attribute("label"))
        .or_else(|| cell.attribute("value"))
        .unwrap_or("")
        .to_owned();
    let style = cell.attribute("style").unwrap_or("").to_owned();
    let visible = wrapper
        .and_then(|node| node.attribute("visible"))
        .or_else(|| cell.attribute("visible"))
        .map(|value| value != "0")
        .unwrap_or(true);
    let geo = cell
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "mxGeometry")
        .map(parse_geometry);
    Some(RawCell {
        id,
        parent: cell.attribute("parent").map(str::to_owned),
        source: cell.attribute("source").map(str::to_owned),
        target: cell.attribute("target").map(str::to_owned),
        value,
        style,
        vertex: cell.attribute("vertex") == Some("1"),
        edge: cell.attribute("edge") == Some("1"),
        visible,
        geo,
    })
}

fn parse_geometry(node: roxmltree::Node<'_, '_>) -> RawGeometry {
    let number = |name: &str| {
        node.attribute(name)
            .and_then(|value| value.trim().parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(-1_000_000.0, 1_000_000.0))
            .unwrap_or(0.0)
    };
    let mut geometry = RawGeometry {
        x: number("x"),
        y: number("y"),
        width: number("width").max(0.0),
        height: number("height").max(0.0),
        relative: node.attribute("relative") == Some("1"),
        offset: Vec2::ZERO,
        source_point: None,
        target_point: None,
        points: Vec::new(),
    };
    for child in node.children().filter(|child| child.is_element()) {
        match child.tag_name().name() {
            "mxPoint" => {
                let point = parse_point(child);
                match child.attribute("as") {
                    Some("sourcePoint") => geometry.source_point = Some(point),
                    Some("targetPoint") => geometry.target_point = Some(point),
                    Some("offset") => geometry.offset = point.to_vec2(),
                    _ => {}
                }
            }
            "Array" if child.attribute("as") == Some("points") => {
                geometry.points = child
                    .children()
                    .filter(|point| point.is_element() && point.tag_name().name() == "mxPoint")
                    .map(parse_point)
                    .collect();
            }
            _ => {}
        }
    }
    geometry
}

fn parse_point(node: roxmltree::Node<'_, '_>) -> Pos2 {
    let number = |name: &str| {
        node.attribute(name)
            .and_then(|value| value.trim().parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(-1_000_000.0, 1_000_000.0))
            .unwrap_or(0.0)
    };
    pos2(number("x"), number("y"))
}

fn origin_of(
    id: &str,
    cells: &[RawCell],
    by_id: &HashMap<String, usize>,
    cache: &mut HashMap<String, Vec2>,
    depth: usize,
) -> Vec2 {
    if let Some(origin) = cache.get(id) {
        return *origin;
    }
    if depth > 64 {
        return Vec2::ZERO;
    }
    let Some(cell) = by_id.get(id).map(|index| &cells[*index]) else {
        return Vec2::ZERO;
    };
    let mut origin = cell
        .parent
        .as_deref()
        .map(|parent| origin_of(parent, cells, by_id, cache, depth + 1))
        .unwrap_or(Vec2::ZERO);
    if !cell.edge {
        if let Some(geo) = cell.geo.as_ref() {
            if geo.relative {
                if let Some(parent) = cell.parent.as_deref().and_then(|p| by_id.get(p)) {
                    let parent = &cells[*parent];
                    if !parent.edge {
                        if let Some(parent_geo) = parent.geo.as_ref() {
                            origin += vec2(
                                geo.x * parent_geo.width + geo.offset.x,
                                geo.y * parent_geo.height + geo.offset.y,
                            );
                        }
                    }
                }
            } else {
                origin += vec2(geo.x, geo.y);
            }
        }
    }
    cache.insert(id.to_owned(), origin);
    origin
}

fn is_hidden(
    id: &str,
    cells: &[RawCell],
    by_id: &HashMap<String, usize>,
    cache: &mut HashMap<String, bool>,
    depth: usize,
) -> bool {
    if let Some(hidden) = cache.get(id) {
        return *hidden;
    }
    if depth > 64 {
        return false;
    }
    let Some(cell) = by_id.get(id).map(|index| &cells[*index]) else {
        return false;
    };
    let hidden = !cell.visible
        || cell
            .parent
            .as_deref()
            .map(|parent| is_hidden(parent, cells, by_id, cache, depth + 1))
            .unwrap_or(false);
    cache.insert(id.to_owned(), hidden);
    hidden
}

fn is_hidden_at(
    index: usize,
    cells: &[RawCell],
    by_id: &HashMap<String, usize>,
    cache: &mut HashMap<String, bool>,
) -> bool {
    is_hidden(&cells[index].id, cells, by_id, cache, 0)
}

fn resolve_style(style: &str, is_edge: bool) -> Style {
    let mut props = HashMap::new();
    if !style.starts_with(';') {
        for (key, value) in named_style(if is_edge {
            "defaultEdge"
        } else {
            "defaultVertex"
        }) {
            props.insert(key.to_owned(), value.to_owned());
        }
    }
    for token in style.split(';') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        if let Some((key, value)) = token.split_once('=') {
            props.insert(key.trim().to_owned(), value.trim().to_owned());
        } else {
            for (key, value) in named_style(token) {
                props.insert(key.to_owned(), value.to_owned());
            }
        }
    }

    let get = |key: &str| props.get(key).map(String::as_str);
    let number = |key: &str, default: f32| {
        get(key)
            .and_then(|value| value.trim().parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .unwrap_or(default)
    };

    let fill_default = if is_edge { None } else { Some(Color32::WHITE) };
    let fill = match get("fillColor") {
        None => fill_default,
        Some("none") => None,
        Some("default") => Some(Color32::WHITE),
        Some(value) => Some(parse_color(value).unwrap_or(Color32::WHITE)),
    };
    let stroke = match get("strokeColor") {
        None => Some(Color32::BLACK),
        Some("none") => None,
        Some("default") => Some(Color32::BLACK),
        Some(value) => Some(parse_color(value).unwrap_or(Color32::BLACK)),
    };
    let font_color = match get("fontColor") {
        None | Some("default") => Color32::BLACK,
        Some("none") => Color32::TRANSPARENT,
        Some(value) => parse_color(value).unwrap_or(Color32::BLACK),
    };
    let label_bg = match get("labelBackgroundColor") {
        None => None,
        Some("none") => None,
        Some("default") => Some(Color32::WHITE),
        Some(value) => parse_color(value),
    };
    let swimlane_fill = match get("swimlaneFillColor") {
        None | Some("none") => None,
        Some("default") => Some(Color32::WHITE),
        Some(value) => parse_color(value),
    };
    let font_style = get("fontStyle")
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let align = match get("align") {
        Some("left") => HAlign::Left,
        Some("right") => HAlign::Right,
        _ => HAlign::Center,
    };
    let valign = match get("verticalAlign") {
        Some("top") => VAlign::Top,
        Some("bottom") => VAlign::Bottom,
        _ => VAlign::Middle,
    };
    let direction = match get("direction") {
        Some("west") => Direction::West,
        Some("north") => Direction::North,
        Some("south") => Direction::South,
        _ => Direction::East,
    };
    let route = if !is_edge {
        EdgeRoute::Straight
    } else {
        match get("edgeStyle") {
            None | Some("none") => EdgeRoute::Straight,
            Some(_) => EdgeRoute::Orthogonal,
        }
    };
    let exit = match (get("exitX"), get("exitY")) {
        (Some(x), Some(y)) => Some(pos2(
            x.trim().parse::<f32>().unwrap_or(0.5).clamp(0.0, 1.0),
            y.trim().parse::<f32>().unwrap_or(0.5).clamp(0.0, 1.0),
        )),
        _ => None,
    };
    let entry = match (get("entryX"), get("entryY")) {
        (Some(x), Some(y)) => Some(pos2(
            x.trim().parse::<f32>().unwrap_or(0.5).clamp(0.0, 1.0),
            y.trim().parse::<f32>().unwrap_or(0.5).clamp(0.0, 1.0),
        )),
        _ => None,
    };
    let dash = get("dashPattern")
        .map(|value| {
            value
                .split_whitespace()
                .filter_map(|part| part.parse::<f32>().ok())
                .filter(|part| part.is_finite() && *part >= 0.0)
                .collect::<Vec<_>>()
        })
        .filter(|dash| dash.len() >= 2)
        .unwrap_or_else(|| vec![3.0, 3.0]);

    Style {
        shape: get("shape")
            .unwrap_or(if is_edge { "connector" } else { "label" })
            .to_owned(),
        fill,
        stroke,
        stroke_width: number("strokeWidth", 1.0).max(0.0),
        dashed: get("dashed") == Some("1"),
        dash,
        fix_dash: get("fixDash") == Some("1"),
        alpha: (number("opacity", 100.0) / 100.0).clamp(0.0, 1.0),
        fill_alpha: (number("fillOpacity", 100.0) / 100.0).clamp(0.0, 1.0),
        stroke_alpha: (number("strokeOpacity", 100.0) / 100.0).clamp(0.0, 1.0),
        rounded: get("rounded") == Some("1"),
        arc_size: number("arcSize", if is_edge { 20.0 } else { 15.0 }),
        absolute_arc_size: get("absoluteArcSize") == Some("1"),
        font_color,
        font_size: number("fontSize", if is_edge { 11.0 } else { 12.0 }).max(1.0),
        bold: font_style & 1 != 0,
        italic: font_style & 2 != 0,
        underline: font_style & 4 != 0,
        align,
        valign,
        spacing: number("spacing", 2.0),
        spacing_l: number("spacingLeft", 0.0),
        spacing_t: number("spacingTop", 0.0),
        spacing_r: number("spacingRight", 0.0),
        spacing_b: number("spacingBottom", 0.0),
        wrap: get("whiteSpace") == Some("wrap"),
        html: get("html") == Some("1"),
        rotation: number("rotation", 0.0),
        direction,
        horizontal: get("horizontal").map(|value| value != "0").unwrap_or(true),
        swimlane_start: number("startSize", 40.0).max(0.0),
        swimlane_fill,
        swimlane_line: get("swimlaneLine")
            .map(|value| value != "0")
            .unwrap_or(true),
        label_bg,
        route,
        curved: get("curved") == Some("1"),
        exit,
        entry,
        start_marker: marker_kind(get("startArrow")),
        end_marker: marker_kind(get("endArrow")),
        start_marker_size: number("startSize", MARKER_SIZE).max(0.0),
        end_marker_size: number("endSize", MARKER_SIZE).max(0.0),
        jetty: jetty_size(&props),
    }
}

fn jetty_size(props: &HashMap<String, String>) -> f32 {
    match props.get("jettySize").map(String::as_str) {
        None => DEFAULT_JETTY,
        Some("auto") => {
            let size = props
                .get("endSize")
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(MARKER_SIZE);
            ((size + DEFAULT_JETTY) / DEFAULT_JETTY).ceil().max(2.0) * DEFAULT_JETTY
        }
        Some(value) => value.parse::<f32>().unwrap_or(DEFAULT_JETTY).max(0.0),
    }
}

fn marker_kind(value: Option<&str>) -> Marker {
    match value {
        Some("classic") | Some("classicThin") => Marker::Classic,
        Some("block") | Some("blockThin") => Marker::Block,
        Some("open") | Some("openThin") => Marker::Open,
        Some("oval") => Marker::Oval,
        Some("diamond") | Some("diamondThin") => Marker::Diamond,
        _ => Marker::None,
    }
}

fn named_style(name: &str) -> Vec<(&'static str, &'static str)> {
    match name {
        "defaultVertex" => vec![
            ("shape", "label"),
            ("fontSize", "12"),
            ("fontFamily", "Helvetica"),
            ("align", "center"),
            ("verticalAlign", "middle"),
            ("fillColor", "default"),
            ("strokeColor", "default"),
            ("fontColor", "default"),
        ],
        "defaultEdge" => vec![
            ("shape", "connector"),
            ("labelBackgroundColor", "default"),
            ("endArrow", "classic"),
            ("fontSize", "11"),
            ("fontFamily", "Helvetica"),
            ("align", "center"),
            ("verticalAlign", "middle"),
            ("rounded", "1"),
            ("strokeColor", "default"),
            ("fontColor", "default"),
        ],
        "text" => vec![
            ("fillColor", "none"),
            ("gradientColor", "none"),
            ("strokeColor", "none"),
            ("align", "left"),
            ("verticalAlign", "top"),
        ],
        "edgeLabel" => {
            let mut style = named_style("text");
            style.extend([("labelBackgroundColor", "default"), ("fontSize", "11")]);
            style
        }
        "label" => vec![
            ("fontStyle", "1"),
            ("align", "left"),
            ("verticalAlign", "middle"),
            ("spacing", "2"),
            ("spacingLeft", "52"),
            ("imageWidth", "42"),
            ("imageHeight", "42"),
            ("rounded", "1"),
        ],
        "icon" => {
            let mut style = named_style("label");
            style.extend([
                ("align", "center"),
                ("imageAlign", "center"),
                ("verticalLabelPosition", "bottom"),
                ("verticalAlign", "top"),
                ("spacingTop", "6"),
                ("labelBackgroundColor", "default"),
                ("spacing", "0"),
                ("spacingLeft", "0"),
                ("fontStyle", "0"),
                ("imageWidth", "48"),
                ("imageHeight", "48"),
            ]);
            style
        }
        "swimlane" => vec![
            ("shape", "swimlane"),
            ("fontSize", "12"),
            ("fontStyle", "1"),
            ("startSize", "23"),
        ],
        "group" => vec![
            ("shape", "group"),
            ("verticalAlign", "top"),
            ("fillColor", "none"),
            ("strokeColor", "none"),
            ("gradientColor", "none"),
            ("pointerEvents", "0"),
        ],
        "ellipse" => vec![("shape", "ellipse")],
        "rhombus" => vec![("shape", "rhombus")],
        "triangle" => vec![("shape", "triangle")],
        "line" => vec![
            ("shape", "line"),
            ("strokeWidth", "4"),
            ("labelBackgroundColor", "default"),
            ("verticalAlign", "top"),
            ("spacingTop", "8"),
        ],
        "image" => vec![
            ("shape", "image"),
            ("labelBackgroundColor", "default"),
            ("verticalAlign", "top"),
            ("verticalLabelPosition", "bottom"),
        ],
        "roundImage" => {
            let mut style = named_style("image");
            style.push(("perimeter", "ellipsePerimeter"));
            style
        }
        "rhombusImage" => {
            let mut style = named_style("image");
            style.push(("perimeter", "rhombusPerimeter"));
            style
        }
        "arrow" => vec![
            ("shape", "arrow"),
            ("edgeStyle", "none"),
            ("fillColor", "default"),
        ],
        "fancy" => vec![("shadow", "1"), ("glass", "1")],
        "gray" => fancy("#F5F5F5", "#666666"),
        "blue" => fancy("#DAE8FC", "#6C8EBF"),
        "green" => fancy("#D5E8D4", "#82B366"),
        "turquoise" => fancy("#D5E8D4", "#6A9153"),
        "yellow" => fancy("#FFF2CC", "#D6B656"),
        "orange" => fancy("#FFCD28", "#D79B00"),
        "red" => fancy("#F8CECC", "#B85450"),
        "pink" => fancy("#E6D0DE", "#996185"),
        "purple" => fancy("#E1D5E7", "#9673A6"),
        "plain-gray" => vec![("fillColor", "#F5F5F5"), ("strokeColor", "#666666")],
        "plain-blue" => vec![("fillColor", "#DAE8FC"), ("strokeColor", "#6C8EBF")],
        "plain-green" => vec![("fillColor", "#D5E8D4"), ("strokeColor", "#82B366")],
        "plain-turquoise" => vec![("fillColor", "#D5E8D4"), ("strokeColor", "#6A9153")],
        "plain-yellow" => vec![("fillColor", "#FFF2CC"), ("strokeColor", "#D6B656")],
        "plain-orange" => vec![("fillColor", "#FFCD28"), ("strokeColor", "#D79B00")],
        "plain-red" => vec![("fillColor", "#F8CECC"), ("strokeColor", "#B85450")],
        "plain-pink" => vec![("fillColor", "#E6D0DE"), ("strokeColor", "#996185")],
        "plain-purple" => vec![("fillColor", "#E1D5E7"), ("strokeColor", "#9673A6")],
        _ => Vec::new(),
    }
}

fn fancy(fill: &'static str, stroke: &'static str) -> Vec<(&'static str, &'static str)> {
    vec![
        ("shadow", "1"),
        ("glass", "1"),
        ("fillColor", fill),
        ("strokeColor", stroke),
    ]
}

fn shape_kind(shape: &str) -> ShapeKind {
    match shape {
        "group" => ShapeKind::Group,
        "ellipse" | "circle" => ShapeKind::Ellipse,
        "doubleEllipse" => ShapeKind::DoubleEllipse,
        "rhombus" => ShapeKind::Rhombus,
        "triangle" => ShapeKind::Triangle,
        "hexagon" => ShapeKind::Hexagon,
        "cylinder" | "cylinder3" => ShapeKind::Cylinder,
        "cloud" => ShapeKind::Cloud,
        "actor" => ShapeKind::Actor,
        "swimlane" => ShapeKind::Swimlane,
        "parallelogram" => ShapeKind::Parallelogram,
        "document" => ShapeKind::Document,
        "text" | "edgeLabel" => ShapeKind::Text,
        "image" => ShapeKind::Image,
        "line" => ShapeKind::Line,
        _ => ShapeKind::Rect,
    }
}

fn parse_color(value: &str) -> Option<Color32> {
    let value = value.trim();
    if let Some(rest) = value.strip_prefix("light-dark(") {
        let first = rest.split(',').next()?.trim();
        return parse_color(first);
    }
    if let Some(hex) = value.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Color32::from_rgb(r, g, b))
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Color32::from_rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Color32::from_rgba_unmultiplied(r, g, b, a))
            }
            _ => None,
        };
    }
    if let Some(rest) = value
        .strip_prefix("rgb(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<f32> = rest
            .split(',')
            .filter_map(|part| part.trim().parse::<f32>().ok())
            .collect();
        if parts.len() >= 3 {
            return Some(Color32::from_rgb(
                parts[0].clamp(0.0, 255.0) as u8,
                parts[1].clamp(0.0, 255.0) as u8,
                parts[2].clamp(0.0, 255.0) as u8,
            ));
        }
    }
    match value.to_ascii_lowercase().as_str() {
        "black" => Some(Color32::BLACK),
        "white" => Some(Color32::WHITE),
        "red" => Some(Color32::from_rgb(0xFF, 0x00, 0x00)),
        "green" => Some(Color32::from_rgb(0x00, 0x80, 0x00)),
        "blue" => Some(Color32::from_rgb(0x00, 0x00, 0xFF)),
        "yellow" => Some(Color32::from_rgb(0xFF, 0xFF, 0x00)),
        "orange" => Some(Color32::from_rgb(0xFF, 0xA5, 0x00)),
        "purple" => Some(Color32::from_rgb(0x80, 0x00, 0x80)),
        "gray" | "grey" => Some(Color32::from_rgb(0x80, 0x80, 0x80)),
        "transparent" => Some(Color32::TRANSPARENT),
        _ => None,
    }
}

fn label_text(value: &str, style: &Style) -> String {
    let text = if style.html {
        html_to_text(value)
    } else {
        value.replace('\r', "").trim().to_owned()
    };
    let text = text.trim();
    if text.chars().count() > 10_000 {
        text.chars().take(10_000).collect()
    } else {
        text.to_owned()
    }
}

fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch == '<' {
            let rest = &html[index + 1..];
            if let Some(end) = rest.find('>') {
                let tag = rest[..end].trim().to_ascii_lowercase();
                let name = tag
                    .trim_start_matches('/')
                    .split([' ', '/', '\t', '\n'])
                    .next()
                    .unwrap_or("");
                let target = index + 1 + end + 1;
                while let Some((next, _)) = chars.peek() {
                    if *next < target {
                        chars.next();
                    } else {
                        break;
                    }
                }
                match name {
                    "br" => out.push('\n'),
                    "div" | "p" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul"
                    | "ol" | "table" | "blockquote" | "pre" => {
                        if !out.ends_with('\n') && !out.is_empty() {
                            out.push('\n');
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }
        out.push(ch);
    }
    let decoded = decode_entities(&out);
    normalize_html_whitespace(&decoded)
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let after = &rest[index..];
        if let Some(end) = after.find(';') {
            if let Some(ch) = entity_char(&after[1..end]) {
                out.push(ch);
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

fn entity_char(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" | "ensp" | "emsp" => Some(' '),
        "ndash" => Some('–'),
        "mdash" => Some('—'),
        "hellip" => Some('…'),
        "middot" => Some('·'),
        "copy" => Some('©'),
        "reg" => Some('®'),
        "trade" => Some('™'),
        "times" => Some('×'),
        "divide" => Some('÷'),
        "deg" => Some('°'),
        "plusmn" => Some('±'),
        "laquo" => Some('«'),
        "raquo" => Some('»'),
        "lsquo" => Some('‘'),
        "rsquo" => Some('’'),
        "ldquo" => Some('“'),
        "rdquo" => Some('”'),
        "bull" => Some('•'),
        _ => {
            let digits = entity.strip_prefix('#')?;
            let code = if let Some(hex) = digits.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                digits.parse::<u32>().ok()?
            };
            char::from_u32(code)
        }
    }
}

fn normalize_html_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for ch in text.chars() {
        match ch {
            '\n' | '\r' => {
                while out.ends_with(' ') {
                    out.pop();
                }
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                space = false;
            }
            ' ' | '\t' => {
                if !space && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                space = true;
            }
            _ => {
                out.push(ch);
                space = false;
            }
        }
    }
    while out.ends_with('\n') || out.ends_with(' ') {
        out.pop();
    }
    out
}

fn edge_label_position(cell: &RawCell, points: &[Pos2]) -> Pos2 {
    let Some(geo) = cell.geo.as_ref() else {
        return path_midpoint(points);
    };
    if geo.relative && points.len() >= 2 {
        let fraction = (0.5 + geo.x / 2.0).clamp(0.0, 1.0);
        let (point, normal) = point_on_path(points, fraction);
        return point + normal * geo.y + geo.offset;
    }
    let mut midpoint = path_midpoint(points);
    midpoint += geo.offset;
    midpoint
}

fn path_midpoint(points: &[Pos2]) -> Pos2 {
    let Some(first) = points.first() else {
        return Pos2::ZERO;
    };
    let Some(last) = points.last() else {
        return *first;
    };
    pos2((first.x + last.x) / 2.0, (first.y + last.y) / 2.0)
}

fn point_on_path(points: &[Pos2], fraction: f32) -> (Pos2, Vec2) {
    let mut total = 0.0;
    for pair in points.windows(2) {
        total += (pair[1] - pair[0]).length();
    }
    let target = total * fraction;
    let mut walked = 0.0;
    for pair in points.windows(2) {
        let segment = pair[1] - pair[0];
        let length = segment.length();
        if length <= f32::EPSILON {
            continue;
        }
        if walked + length >= target {
            let t = ((target - walked) / length).clamp(0.0, 1.0);
            let normal = vec2(segment.y, -segment.x) / length;
            return (pair[0] + segment * t, normal);
        }
        walked += length;
    }
    let last = points[points.len() - 1];
    let prev = points[points.len() - 2];
    let segment = last - prev;
    let length = segment.length().max(f32::EPSILON);
    (last, vec2(segment.y, -segment.x) / length)
}

fn route_edge(
    cell: &RawCell,
    style: &Style,
    origin: Vec2,
    terminals: &HashMap<String, Terminal>,
) -> Option<Vec<Pos2>> {
    let geo = cell.geo.as_ref();
    let waypoints: Vec<Pos2> = geo
        .map(|geo| geo.points.iter().map(|point| *point + origin).collect())
        .unwrap_or_default();
    let source_point = geo
        .and_then(|geo| geo.source_point)
        .map(|point| point + origin);
    let target_point = geo
        .and_then(|geo| geo.target_point)
        .map(|point| point + origin);
    let source = cell.source.as_deref().and_then(|id| terminals.get(id));
    let target = cell.target.as_deref().and_then(|id| terminals.get(id));

    if source.is_none() && source_point.is_none() {
        return None;
    }
    if target.is_none() && target_point.is_none() {
        return None;
    }

    if let (Some(source), Some(target)) = (source, target) {
        let points = if style.route == EdgeRoute::Straight {
            let start = style
                .exit
                .map(|fraction| pinned_point(source.rect, fraction))
                .or_else(|| {
                    let toward = waypoints
                        .first()
                        .copied()
                        .unwrap_or_else(|| target.rect.center());
                    Some(perimeter_point(source.rect, source.shape, toward, false))
                })?;
            let end = style
                .entry
                .map(|fraction| pinned_point(target.rect, fraction))
                .or_else(|| {
                    let toward = waypoints
                        .last()
                        .copied()
                        .unwrap_or_else(|| source.rect.center());
                    Some(perimeter_point(target.rect, target.shape, toward, false))
                })?;
            let mut points = Vec::with_capacity(waypoints.len() + 2);
            points.push(start);
            points.extend(waypoints.iter().copied());
            points.push(end);
            points
        } else {
            let (source_side, target_side) = {
                let mut source_side = style.exit.map(fraction_side);
                let mut target_side = style.entry.map(fraction_side);
                if source_side.is_none() {
                    source_side = waypoints
                        .first()
                        .map(|point| nearest_side(source.rect, *point))
                        .or_else(|| {
                            style.entry.map(|entry| {
                                nearest_side(source.rect, pinned_point(target.rect, entry))
                            })
                        })
                        .or_else(|| Some(infer_sides(source.rect, target.rect).0));
                }
                if target_side.is_none() {
                    target_side = waypoints
                        .last()
                        .map(|point| nearest_side(target.rect, *point))
                        .or_else(|| {
                            style.exit.map(|exit| {
                                nearest_side(target.rect, pinned_point(source.rect, exit))
                            })
                        })
                        .or_else(|| Some(infer_sides(source.rect, target.rect).1));
                }
                (
                    source_side.unwrap_or(Side::East),
                    target_side.unwrap_or(Side::West),
                )
            };
            let start = style
                .exit
                .map(|fraction| pinned_point(source.rect, fraction))
                .unwrap_or_else(|| side_anchor(source.rect, source_side, 0.5));
            let end = style
                .entry
                .map(|fraction| pinned_point(target.rect, fraction))
                .unwrap_or_else(|| side_anchor(target.rect, target_side, 0.5));
            if waypoints.is_empty() && same_rect(source.rect, target.rect) {
                return Some(dedup_points(loop_route(
                    source.rect,
                    source_side,
                    start,
                    target_side,
                    end,
                    style.jetty.max(16.0),
                )));
            }
            if waypoints.is_empty() {
                let mut points = orth_route(
                    source.rect,
                    source_side,
                    start,
                    target.rect,
                    target_side,
                    end,
                    style.jetty,
                );
                if style.exit.is_none() {
                    if let Some(second) = points.get(1).copied() {
                        points[0] = perimeter_point(source.rect, source.shape, second, true);
                    }
                }
                if style.entry.is_none() {
                    let len = points.len();
                    if len >= 2 {
                        points[len - 1] =
                            perimeter_point(target.rect, target.shape, points[len - 2], true);
                    }
                }
                points
            } else {
                let first_horizontal = if style.exit.is_some() {
                    matches!(source_side, Side::East | Side::West)
                } else {
                    let first = waypoints.first().copied().unwrap_or(end);
                    (first.x - start.x).abs() >= (first.y - start.y).abs()
                };
                let mut points = orth_through(start, &waypoints, end, first_horizontal);
                if style.exit.is_none() {
                    if let Some(second) = points.get(1).copied() {
                        points[0] = perimeter_point(source.rect, source.shape, second, true);
                    }
                }
                if style.entry.is_none() {
                    let len = points.len();
                    if len >= 2 {
                        points[len - 1] =
                            perimeter_point(target.rect, target.shape, points[len - 2], true);
                    }
                }
                points
            }
        };
        return Some(dedup_points(points));
    }

    let mut points = Vec::with_capacity(waypoints.len() + 2);
    if let Some(source) = source {
        let toward = waypoints
            .first()
            .copied()
            .or(target_point)
            .unwrap_or_else(|| source.rect.center());
        points.push(
            style
                .exit
                .map(|fraction| pinned_point(source.rect, fraction))
                .unwrap_or_else(|| perimeter_point(source.rect, source.shape, toward, false)),
        );
    } else {
        points.push(source_point?);
    }
    points.extend(waypoints.iter().copied());
    if let Some(target) = target {
        let toward = waypoints
            .last()
            .copied()
            .or(source_point)
            .unwrap_or_else(|| target.rect.center());
        points.push(
            style
                .entry
                .map(|fraction| pinned_point(target.rect, fraction))
                .unwrap_or_else(|| perimeter_point(target.rect, target.shape, toward, false)),
        );
    } else {
        points.push(target_point?);
    }
    Some(dedup_points(points))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    North,
    South,
    East,
    West,
}

fn side_direction(side: Side) -> Vec2 {
    match side {
        Side::North => vec2(0.0, -1.0),
        Side::South => vec2(0.0, 1.0),
        Side::East => vec2(1.0, 0.0),
        Side::West => vec2(-1.0, 0.0),
    }
}

fn side_anchor(rect: Rect, side: Side, cross: f32) -> Pos2 {
    match side {
        Side::North => pos2(rect.left() + cross * rect.width(), rect.top()),
        Side::South => pos2(rect.left() + cross * rect.width(), rect.bottom()),
        Side::East => pos2(rect.right(), rect.top() + cross * rect.height()),
        Side::West => pos2(rect.left(), rect.top() + cross * rect.height()),
    }
}

fn fraction_side(fraction: Pos2) -> Side {
    let dx = (fraction.x - 0.5).abs();
    let dy = (fraction.y - 0.5).abs();
    if dx >= dy {
        if fraction.x <= 0.5 {
            Side::West
        } else {
            Side::East
        }
    } else if fraction.y <= 0.5 {
        Side::North
    } else {
        Side::South
    }
}

fn nearest_side(rect: Rect, point: Pos2) -> Side {
    let center = rect.center();
    let dx = point.x - center.x;
    let dy = point.y - center.y;
    if dx.abs() >= dy.abs() {
        if dx >= 0.0 {
            Side::East
        } else {
            Side::West
        }
    } else if dy >= 0.0 {
        Side::South
    } else {
        Side::North
    }
}

fn infer_sides(source: Rect, target: Rect) -> (Side, Side) {
    let left_gap = source.left() - target.right();
    let right_gap = target.left() - source.right();
    let top_gap = source.top() - target.bottom();
    let bottom_gap = target.top() - source.bottom();

    let horizontal = if left_gap > 0.0 && left_gap >= right_gap {
        Some((Side::West, Side::East))
    } else if right_gap > 0.0 {
        Some((Side::East, Side::West))
    } else {
        None
    };
    let vertical = if top_gap > 0.0 && top_gap >= bottom_gap {
        Some((Side::North, Side::South))
    } else if bottom_gap > 0.0 {
        Some((Side::South, Side::North))
    } else {
        None
    };

    match (horizontal, vertical) {
        (Some(_), Some(_)) => {
            let delta = target.center() - source.center();
            let source_side = if delta.x >= 0.0 {
                Side::East
            } else {
                Side::West
            };
            let target_side = if delta.y >= 0.0 {
                Side::North
            } else {
                Side::South
            };
            (source_side, target_side)
        }
        (Some(pair), None) => pair,
        (None, Some(pair)) => pair,
        (None, None) => {
            let delta = target.center() - source.center();
            if delta.x.abs() >= delta.y.abs() {
                if delta.x >= 0.0 {
                    (Side::East, Side::West)
                } else {
                    (Side::West, Side::East)
                }
            } else if delta.y >= 0.0 {
                (Side::South, Side::North)
            } else {
                (Side::North, Side::South)
            }
        }
    }
}

fn same_rect(a: Rect, b: Rect) -> bool {
    (a.min - b.min).length() < 0.5 && (a.size() - b.size()).length() < 0.5
}

fn loop_route(
    rect: Rect,
    source_side: Side,
    start: Pos2,
    target_side: Side,
    end: Pos2,
    stub: f32,
) -> Vec<Pos2> {
    let source_horizontal = matches!(source_side, Side::East | Side::West);
    let target_horizontal = matches!(target_side, Side::East | Side::West);
    let source_stub = if source_horizontal {
        pos2(
            if source_side == Side::East {
                rect.right() + stub
            } else {
                rect.left() - stub
            },
            start.y,
        )
    } else {
        pos2(
            start.x,
            if source_side == Side::South {
                rect.bottom() + stub
            } else {
                rect.top() - stub
            },
        )
    };
    let target_stub = if target_horizontal {
        pos2(
            if target_side == Side::East {
                rect.right() + stub
            } else {
                rect.left() - stub
            },
            end.y,
        )
    } else {
        pos2(
            end.x,
            if target_side == Side::South {
                rect.bottom() + stub
            } else {
                rect.top() - stub
            },
        )
    };
    let mut points = vec![start];
    push_distinct(&mut points, source_stub);
    if source_horizontal && target_horizontal {
        if (source_side == Side::East) == (target_side == Side::East) {
            push_distinct(&mut points, pos2(source_stub.x, target_stub.y));
        } else {
            let channel = rect.top() - stub;
            push_distinct(&mut points, pos2(source_stub.x, channel));
            push_distinct(&mut points, pos2(target_stub.x, channel));
        }
    } else if !source_horizontal && !target_horizontal {
        if (source_side == Side::South) == (target_side == Side::South) {
            push_distinct(&mut points, pos2(target_stub.x, source_stub.y));
        } else {
            let channel = rect.left() - stub;
            push_distinct(&mut points, pos2(channel, source_stub.y));
            push_distinct(&mut points, pos2(channel, target_stub.y));
        }
    } else {
        push_distinct(&mut points, pos2(source_stub.x, target_stub.y));
    }
    push_distinct(&mut points, target_stub);
    points.push(end);
    dedup_points(points)
}

fn orth_route(
    source: Rect,
    source_side: Side,
    start: Pos2,
    target: Rect,
    target_side: Side,
    end: Pos2,
    jetty: f32,
) -> Vec<Pos2> {
    let source_dir = side_direction(source_side);
    let target_dir = side_direction(target_side);
    let source_horizontal = matches!(source_side, Side::East | Side::West);
    let target_horizontal = matches!(target_side, Side::East | Side::West);
    let mut points = Vec::with_capacity(5);
    points.push(start);

    let facing = match (source_side, target_side) {
        (Side::East, Side::West) => target.center().x >= source.center().x,
        (Side::West, Side::East) => target.center().x <= source.center().x,
        (Side::South, Side::North) => target.center().y >= source.center().y,
        (Side::North, Side::South) => target.center().y <= source.center().y,
        _ => false,
    };

    if facing && source_horizontal == target_horizontal {
        if source_horizontal {
            let (near, far) = if source_side == Side::East {
                (source.right(), target.left())
            } else {
                (target.right(), source.left())
            };
            let mid = if (source_side == Side::East && far > near)
                || (source_side == Side::West && near > far)
            {
                (near + far) / 2.0
            } else if source_side == Side::East {
                source.right().max(target.right()) + jetty
            } else {
                source.left().min(target.left()) - jetty
            };
            points.push(pos2(mid, start.y));
            points.push(pos2(mid, end.y));
        } else {
            let (near, far) = if source_side == Side::South {
                (source.bottom(), target.top())
            } else {
                (target.bottom(), source.top())
            };
            let mid = if (source_side == Side::South && far > near)
                || (source_side == Side::North && near > far)
            {
                (near + far) / 2.0
            } else if source_side == Side::South {
                source.bottom().max(target.bottom()) + jetty
            } else {
                source.top().min(target.top()) - jetty
            };
            points.push(pos2(start.x, mid));
            points.push(pos2(end.x, mid));
        }
    } else if source_horizontal != target_horizontal {
        let bend = if source_horizontal {
            pos2(end.x, start.y)
        } else {
            pos2(start.x, end.y)
        };
        let along_source = if source_side == Side::East {
            bend.x >= start.x - 0.01
        } else if source_side == Side::West {
            bend.x <= start.x + 0.01
        } else if source_side == Side::South {
            bend.y >= start.y - 0.01
        } else {
            bend.y <= start.y + 0.01
        };
        let along_target = if target_side == Side::North {
            bend.y <= end.y + 0.01
        } else if target_side == Side::South {
            bend.y >= end.y - 0.01
        } else if target_side == Side::East {
            bend.x >= end.x - 0.01
        } else {
            bend.x <= end.x + 0.01
        };
        if along_source && along_target {
            points.push(bend);
        } else {
            let source_stub = start + source_dir * jetty;
            let target_stub = end + target_dir * jetty;
            push_distinct(&mut points, source_stub);
            push_distinct(&mut points, pos2(source_stub.x, target_stub.y));
            push_distinct(&mut points, target_stub);
        }
    } else if source_horizontal {
        let channel = if source_side == Side::East {
            source.right().max(target.right()) + jetty
        } else {
            source.left().min(target.left()) - jetty
        };
        points.push(pos2(channel, start.y));
        points.push(pos2(channel, end.y));
    } else {
        let channel = if source_side == Side::South {
            source.bottom().max(target.bottom()) + jetty
        } else {
            source.top().min(target.top()) - jetty
        };
        points.push(pos2(start.x, channel));
        points.push(pos2(end.x, channel));
    }
    points.push(end);
    dedup_points(points)
}

fn orth_through(
    start: Pos2,
    waypoints: &[Pos2],
    end: Pos2,
    mut first_horizontal: bool,
) -> Vec<Pos2> {
    let mut points = Vec::with_capacity(waypoints.len() + 3);
    points.push(start);
    for waypoint in waypoints.iter().copied().chain(std::iter::once(end)) {
        let Some(previous) = points.last().copied() else {
            break;
        };
        let dx = (waypoint.x - previous.x).abs() > 0.01;
        let dy = (waypoint.y - previous.y).abs() > 0.01;
        if dx && dy {
            let bend = if first_horizontal {
                pos2(waypoint.x, previous.y)
            } else {
                pos2(previous.x, waypoint.y)
            };
            push_distinct(&mut points, bend);
            first_horizontal = !first_horizontal;
            push_distinct(&mut points, waypoint);
        } else if dx {
            first_horizontal = true;
            push_distinct(&mut points, waypoint);
        } else if dy {
            first_horizontal = false;
            push_distinct(&mut points, waypoint);
        }
    }
    dedup_points(points)
}

fn push_distinct(points: &mut Vec<Pos2>, point: Pos2) {
    if points
        .last()
        .map(|last| (*last - point).length() > 0.01)
        .unwrap_or(true)
    {
        points.push(point);
    }
}

fn dedup_points(points: Vec<Pos2>) -> Vec<Pos2> {
    let mut result: Vec<Pos2> = Vec::with_capacity(points.len());
    for point in points {
        push_distinct(&mut result, point);
    }
    if result.len() >= 3 {
        let mut simplified = Vec::with_capacity(result.len());
        simplified.push(result[0]);
        for index in 1..result.len() - 1 {
            let prev = simplified[simplified.len() - 1];
            let next = result[index + 1];
            let current = result[index];
            let incoming = current - prev;
            let outgoing = next - current;
            let same_direction = incoming.x * outgoing.x >= 0.0
                && incoming.y * outgoing.y >= 0.0
                && (incoming.x * outgoing.y - incoming.y * outgoing.x).abs() < 0.01;
            if !same_direction {
                simplified.push(current);
            }
        }
        simplified.push(result[result.len() - 1]);
        return simplified;
    }
    result
}

fn pinned_point(rect: Rect, fraction: Pos2) -> Pos2 {
    let point = pos2(
        rect.left() + fraction.x * rect.width(),
        rect.top() + fraction.y * rect.height(),
    );
    let center = rect.center();
    if (point - center).length() <= 0.01 {
        return point;
    }
    let dx = point.x - center.x;
    let dy = point.y - center.y;
    let tx = if dx.abs() > f32::EPSILON {
        (rect.width() / 2.0) / dx.abs()
    } else {
        f32::INFINITY
    };
    let ty = if dy.abs() > f32::EPSILON {
        (rect.height() / 2.0) / dy.abs()
    } else {
        f32::INFINITY
    };
    let t = tx.min(ty);
    if t <= 1.0 {
        pos2(center.x + dx * t, center.y + dy * t)
    } else {
        point
    }
}

fn perimeter_point(rect: Rect, shape: ShapeKind, toward: Pos2, orthogonal: bool) -> Pos2 {
    let center = rect.center();
    let dx = toward.x - center.x;
    let dy = toward.y - center.y;
    if dx.abs() <= f32::EPSILON && dy.abs() <= f32::EPSILON {
        return center;
    }
    if orthogonal {
        let half_w = (rect.width() / 2.0).max(0.01);
        let half_h = (rect.height() / 2.0).max(0.01);
        return if dx.abs() / half_w >= dy.abs() / half_h {
            pos2(
                if dx >= 0.0 { rect.right() } else { rect.left() },
                toward.y.clamp(rect.top(), rect.bottom()),
            )
        } else {
            pos2(
                toward.x.clamp(rect.left(), rect.right()),
                if dy >= 0.0 { rect.bottom() } else { rect.top() },
            )
        };
    }
    let half_w = (rect.width() / 2.0).max(0.01);
    let half_h = (rect.height() / 2.0).max(0.01);
    let t = match shape {
        ShapeKind::Ellipse | ShapeKind::DoubleEllipse => {
            1.0 / ((dx / half_w).powi(2) + (dy / half_h).powi(2))
                .sqrt()
                .max(f32::EPSILON)
        }
        ShapeKind::Rhombus => 1.0 / ((dx.abs() / half_w) + (dy.abs() / half_h)).max(f32::EPSILON),
        _ => {
            let tx = if dx.abs() > f32::EPSILON {
                half_w / dx.abs()
            } else {
                f32::INFINITY
            };
            let ty = if dy.abs() > f32::EPSILON {
                half_h / dy.abs()
            } else {
                f32::INFINITY
            };
            tx.min(ty)
        }
    };
    pos2(center.x + dx * t, center.y + dy * t)
}

fn union_rect(bounds: Option<Rect>, rect: Rect) -> Rect {
    match bounds {
        Some(bounds) => bounds.union(rect),
        None => rect,
    }
}

pub fn show(
    ui: &mut egui::Ui,
    diagram: &Diagram,
    width: f32,
    palette: &Palette,
    sense: egui::Sense,
) -> egui::Response {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        show_inner(ui, diagram, width, palette, sense)
    })) {
        Ok(response) => response,
        Err(_) => {
            let rect = show_error(
                ui,
                width,
                crate::tr!(
                    "draw.io 图表渲染失败",
                    "Failed to render the draw.io diagram"
                ),
                palette,
            );
            ui.interact(rect, ui.id().with("stilus_drawio_render_error"), sense)
        }
    }
}

fn show_inner(
    ui: &mut egui::Ui,
    diagram: &Diagram,
    width: f32,
    palette: &Palette,
    sense: egui::Sense,
) -> egui::Response {
    let width = width.max(80.0);
    let available = (width - 2.0 * CANVAS_PADDING).max(20.0);
    let scale = (available / diagram.bounds().width().max(1.0)).min(1.0);
    let height = (diagram.bounds().height() * scale + 2.0 * CANVAS_PADDING).max(40.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect(
        rect,
        CornerRadius::same(8),
        diagram.background(),
        Stroke::new(1.0, palette.border),
        StrokeKind::Inside,
    );
    let offset = rect.min + vec2(CANVAS_PADDING, CANVAS_PADDING);
    for item in diagram.display_items(scale) {
        match item {
            DisplayItem::Path(path) => paint_path(&painter, &path, offset),
            DisplayItem::Text(text) => paint_text(ui, &painter, &text, offset),
        }
    }
    response
}

pub fn show_error(ui: &mut egui::Ui, width: f32, message: &str, palette: &Palette) -> Rect {
    let width = width.max(80.0);
    let galley = ui.painter().layout(
        message.to_owned(),
        FontId::new(11.0, fonts::document_family()),
        palette.danger,
        (width - 28.0).max(40.0),
    );
    let height = galley.size().y + 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect(
        rect,
        CornerRadius::same(6),
        palette.code_bg,
        Stroke::new(1.0, palette.danger),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + vec2(14.0, 12.0), galley, palette.danger);
    rect
}

pub(crate) enum DisplayItem {
    Path(PathSpec),
    Text(TextSpec),
}

pub(crate) struct PathSpec {
    pub(crate) points: Vec<Pos2>,
    pub(crate) closed: bool,
    pub(crate) fill: Option<Color32>,
    pub(crate) mesh: bool,
    pub(crate) stroke: Option<StrokeSpec>,
    pub(crate) rotation: Option<Rotation>,
}

#[derive(Clone)]
pub(crate) struct StrokeSpec {
    pub(crate) width: f32,
    pub(crate) color: Color32,
    pub(crate) dash: Option<(f32, f32)>,
}

pub(crate) struct TextSpec {
    pub(crate) text: String,
    pub(crate) anchor: TextAnchor,
    pub(crate) font_size: f32,
    pub(crate) color: Color32,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) align: HAlign,
    pub(crate) valign: VAlign,
    pub(crate) wrap: bool,
    pub(crate) insets: [f32; 4],
    pub(crate) background: Option<Color32>,
    pub(crate) background_pad: f32,
    pub(crate) rotation: Option<Rotation>,
}

pub(crate) enum TextAnchor {
    Bounds(Rect),
    Center(Pos2),
}

#[derive(Clone, Copy)]
pub(crate) struct Rotation {
    pub(crate) center: Pos2,
    pub(crate) angle: f32,
}

impl Diagram {
    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    pub(crate) fn background(&self) -> Color32 {
        self.background
    }

    pub(crate) fn display_items(&self, scale: f32) -> Vec<DisplayItem> {
        let origin = self.bounds.min;
        let mut items = Vec::new();
        for cell in &self.cells {
            match cell {
                DrawCell::Vertex(vertex) => vertex_items(vertex, origin, scale, &mut items),
                DrawCell::Edge(edge) => edge_items(edge, origin, scale, &mut items),
            }
        }
        items
    }
}

fn display_point(point: Pos2, origin: Pos2, scale: f32) -> Pos2 {
    ((point - origin) * scale).to_pos2()
}

fn display_rect(rect: Rect, origin: Pos2, scale: f32) -> Rect {
    Rect::from_min_max(
        display_point(rect.min, origin, scale),
        display_point(rect.max, origin, scale),
    )
}

fn fill_color(style: &Style) -> Option<Color32> {
    style
        .fill
        .map(|color| with_alpha(color, style.alpha * style.fill_alpha))
        .filter(|color| *color != Color32::TRANSPARENT)
}

fn stroke_spec(style: &Style, scale: f32) -> Option<StrokeSpec> {
    let stroke = style.stroke?;
    if style.stroke_width <= 0.0 {
        return None;
    }
    let color = with_alpha(stroke, style.alpha * style.stroke_alpha);
    if color == Color32::TRANSPARENT {
        return None;
    }
    let dash = style.dashed.then(|| {
        let unit = if style.fix_dash {
            scale
        } else {
            scale * style.stroke_width.max(0.5)
        };
        let first = style.dash.first().copied().unwrap_or(3.0).max(0.5) * unit;
        let second = style.dash.get(1).copied().unwrap_or(3.0).max(0.5) * unit;
        (first, second)
    });
    Some(StrokeSpec {
        width: (style.stroke_width * scale).max(0.3),
        color,
        dash,
    })
}

fn vertex_items(vertex: &Vertex, origin: Pos2, scale: f32, items: &mut Vec<DisplayItem>) {
    let style = &vertex.style;
    let rect = display_rect(vertex.rect, origin, scale);
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let rotation = (style.rotation.abs() > 0.001).then(|| Rotation {
        center: rect.center(),
        angle: style.rotation.to_radians(),
    });
    let swimlane_start = if vertex.shape == ShapeKind::Swimlane {
        (style.swimlane_start * scale).min(if style.horizontal {
            rect.height()
        } else {
            rect.width()
        })
    } else {
        0.0
    };
    let mut label_bounds = rect;
    if vertex.shape == ShapeKind::DoubleEllipse {
        let margin = (3.0 * scale)
            .min(rect.width() / 5.0)
            .min(rect.height() / 5.0);
        label_bounds = rect.shrink(margin);
    }
    if vertex.shape == ShapeKind::Swimlane {
        label_bounds = if style.horizontal {
            Rect::from_min_size(rect.min, vec2(rect.width(), swimlane_start))
        } else {
            Rect::from_min_size(rect.min, vec2(swimlane_start, rect.height()))
        };
    }

    match vertex.shape {
        ShapeKind::Group | ShapeKind::Line => {}
        ShapeKind::Swimlane => {
            if let Some(fill) = fill_color(style) {
                let header = if style.horizontal {
                    Rect::from_min_size(rect.min, vec2(rect.width(), swimlane_start))
                } else {
                    Rect::from_min_size(rect.min, vec2(swimlane_start, rect.height()))
                };
                items.push(DisplayItem::Path(PathSpec {
                    points: rounded_rect_points(header, 0.0),
                    closed: true,
                    fill: Some(fill),
                    mesh: false,
                    stroke: None,
                    rotation,
                }));
            }
            if let Some(fill) = style
                .swimlane_fill
                .map(|color| with_alpha(color, style.alpha * style.fill_alpha))
                .filter(|color| *color != Color32::TRANSPARENT)
            {
                let body = if style.horizontal {
                    Rect::from_min_max(pos2(rect.left(), rect.top() + swimlane_start), rect.max)
                } else {
                    Rect::from_min_max(pos2(rect.left() + swimlane_start, rect.top()), rect.max)
                };
                if body.width() > 0.0 && body.height() > 0.0 {
                    items.push(DisplayItem::Path(PathSpec {
                        points: rounded_rect_points(body, 0.0),
                        closed: true,
                        fill: Some(fill),
                        mesh: false,
                        stroke: None,
                        rotation,
                    }));
                }
            }
            let outline = rounded_rect_points(rect, rounded_radius(rect, style));
            if let Some(stroke) = stroke_spec(style, scale) {
                items.push(DisplayItem::Path(PathSpec {
                    points: outline,
                    closed: true,
                    fill: None,
                    mesh: false,
                    stroke: Some(stroke),
                    rotation,
                }));
            }
            if style.swimlane_line {
                if let Some(stroke) = stroke_spec(style, scale) {
                    let line = if style.horizontal {
                        vec![
                            pos2(rect.left(), rect.top() + swimlane_start),
                            pos2(rect.right(), rect.top() + swimlane_start),
                        ]
                    } else {
                        vec![
                            pos2(rect.left() + swimlane_start, rect.top()),
                            pos2(rect.left() + swimlane_start, rect.bottom()),
                        ]
                    };
                    items.push(DisplayItem::Path(PathSpec {
                        points: line,
                        closed: false,
                        fill: None,
                        mesh: false,
                        stroke: Some(stroke),
                        rotation,
                    }));
                }
            }
        }
        ShapeKind::Text | ShapeKind::Image => {}
        kind => {
            let outline = shape_outline(kind, rect, style, scale);
            if outline.len() >= 3 {
                if let Some(fill) = fill_color(style) {
                    items.push(DisplayItem::Path(PathSpec {
                        points: outline.clone(),
                        closed: true,
                        fill: Some(fill),
                        mesh: matches!(kind, ShapeKind::Cloud | ShapeKind::Actor),
                        stroke: None,
                        rotation,
                    }));
                }
                if let Some(stroke) = stroke_spec(style, scale) {
                    items.push(DisplayItem::Path(PathSpec {
                        points: outline,
                        closed: true,
                        fill: None,
                        mesh: false,
                        stroke: Some(stroke),
                        rotation,
                    }));
                }
                if kind == ShapeKind::DoubleEllipse {
                    let margin = (3.0 * scale)
                        .min(rect.width() / 5.0)
                        .min(rect.height() / 5.0);
                    let inner = rect.shrink(margin);
                    if inner.width() > 0.0 && inner.height() > 0.0 {
                        if let Some(stroke) = stroke_spec(style, scale) {
                            items.push(DisplayItem::Path(PathSpec {
                                points: ellipse_points(inner),
                                closed: true,
                                fill: None,
                                mesh: false,
                                stroke: Some(stroke),
                                rotation,
                            }));
                        }
                    }
                }
            }
        }
    }

    if !vertex.label.is_empty() {
        items.push(DisplayItem::Text(TextSpec {
            text: vertex.label.clone(),
            anchor: TextAnchor::Bounds(label_bounds),
            font_size: (style.font_size * scale).clamp(1.0, 256.0),
            color: with_alpha(style.font_color, style.alpha),
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            align: style.align,
            valign: style.valign,
            wrap: style.wrap,
            insets: [
                (style.spacing + style.spacing_l) * scale,
                (style.spacing + style.spacing_t) * scale,
                (style.spacing + style.spacing_r) * scale,
                (style.spacing + style.spacing_b) * scale,
            ],
            background: style
                .label_bg
                .map(|color| with_alpha(color, style.alpha))
                .filter(|color| *color != Color32::TRANSPARENT),
            background_pad: 2.0 * scale,
            rotation,
        }));
    }
}

fn edge_items(edge: &Edge, origin: Pos2, scale: f32, items: &mut Vec<DisplayItem>) {
    if edge.points.len() < 2 {
        return;
    }
    let mut points: Vec<Pos2> = edge
        .points
        .iter()
        .map(|point| display_point(*point, origin, scale))
        .collect();
    let stroke_color = edge
        .style
        .stroke
        .map(|color| with_alpha(color, edge.style.alpha * edge.style.stroke_alpha))
        .unwrap_or(Color32::TRANSPARENT);
    let width = (edge.style.stroke_width * scale).max(0.4);

    let start_marker = build_marker(
        edge.style.start_marker,
        &points,
        true,
        edge.style.start_marker_size * scale,
        width,
        stroke_color,
    );
    let end_marker = build_marker(
        edge.style.end_marker,
        &points,
        false,
        edge.style.end_marker_size * scale,
        width,
        stroke_color,
    );
    if let Some((_, endpoint)) = &start_marker {
        points[0] = *endpoint;
    }
    if let Some((_, endpoint)) = &end_marker {
        let last = points.len() - 1;
        points[last] = *endpoint;
    }
    let path = if edge.style.curved {
        sample_curved(&points)
    } else if edge.style.rounded {
        round_polyline(&points, (edge.style.arc_size / 2.0 * scale).max(0.0))
    } else {
        points
    };
    if stroke_color != Color32::TRANSPARENT {
        let dash = edge.style.dashed.then(|| {
            let unit = if edge.style.fix_dash {
                scale
            } else {
                scale * edge.style.stroke_width.max(0.5)
            };
            let first = edge.style.dash.first().copied().unwrap_or(3.0).max(0.5) * unit;
            let second = edge.style.dash.get(1).copied().unwrap_or(3.0).max(0.5) * unit;
            (first, second)
        });
        items.push(DisplayItem::Path(PathSpec {
            points: path,
            closed: false,
            fill: None,
            mesh: false,
            stroke: Some(StrokeSpec {
                width,
                color: stroke_color,
                dash,
            }),
            rotation: None,
        }));
    }
    if let Some((shapes, _)) = start_marker {
        items.extend(shapes.into_iter().map(DisplayItem::Path));
    }
    if let Some((shapes, _)) = end_marker {
        items.extend(shapes.into_iter().map(DisplayItem::Path));
    }

    if !edge.label.is_empty() {
        items.push(DisplayItem::Text(TextSpec {
            text: edge.label.clone(),
            anchor: TextAnchor::Center(display_point(edge.label_pos, origin, scale)),
            font_size: (edge.style.font_size * scale).clamp(1.0, 256.0),
            color: with_alpha(edge.style.font_color, edge.style.alpha),
            bold: edge.style.bold,
            italic: edge.style.italic,
            underline: edge.style.underline,
            align: HAlign::Center,
            valign: VAlign::Middle,
            wrap: false,
            insets: [0.0; 4],
            background: edge
                .style
                .label_bg
                .map(|color| with_alpha(color, edge.style.alpha))
                .filter(|color| *color != Color32::TRANSPARENT),
            background_pad: 2.0 * scale,
            rotation: None,
        }));
    }
}

fn paint_path(painter: &egui::Painter, path: &PathSpec, offset: Pos2) {
    if path.points.is_empty() {
        return;
    }
    let mut points: Vec<Pos2> = path
        .points
        .iter()
        .map(|point| offset + point.to_vec2())
        .collect();
    if let Some(rotation) = path.rotation {
        let pivot = offset + rotation.center.to_vec2();
        for point in &mut points {
            *point = rotate_point(*point, pivot, rotation.angle);
        }
    }
    if let Some(fill) = path.fill {
        if fill != Color32::TRANSPARENT && points.len() >= 3 {
            if path.mesh {
                painter.add(mesh_shape(&points, fill));
            } else {
                painter.add(Shape::Path(egui::epaint::PathShape {
                    points: points.clone(),
                    closed: path.closed,
                    fill,
                    stroke: egui::epaint::PathStroke::NONE,
                }));
            }
        }
    }
    if let Some(stroke) = &path.stroke {
        if stroke.color != Color32::TRANSPARENT && stroke.width > 0.0 {
            if let Some((dash, gap)) = stroke.dash {
                let mut line = points.clone();
                if path.closed {
                    if let Some(first) = points.first() {
                        line.push(*first);
                    }
                }
                painter.extend(Shape::dashed_line(
                    &line,
                    Stroke::new(stroke.width, stroke.color),
                    dash.max(0.5),
                    gap.max(0.5),
                ));
            } else {
                painter.add(Shape::Path(egui::epaint::PathShape {
                    points,
                    closed: path.closed,
                    fill: Color32::TRANSPARENT,
                    stroke: Stroke::new(stroke.width, stroke.color).into(),
                }));
            }
        }
    }
}

fn mesh_shape(points: &[Pos2], fill: Color32) -> Shape {
    let mut center = Vec2::ZERO;
    for point in points {
        center += point.to_vec2();
    }
    center /= points.len() as f32;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center.to_pos2(), fill);
    for point in points {
        mesh.colored_vertex(*point, fill);
    }
    let count = points.len() as u32;
    for index in 0..count {
        mesh.add_triangle(0, 1 + index, 1 + (index + 1) % count);
    }
    Shape::mesh(mesh)
}

fn paint_text(ui: &egui::Ui, painter: &egui::Painter, spec: &TextSpec, offset: Pos2) {
    if spec.text.is_empty() {
        return;
    }
    let (inner, wrap_width, anchor) = match spec.anchor {
        TextAnchor::Bounds(bounds) => {
            let bounds =
                Rect::from_min_max(offset + bounds.min.to_vec2(), offset + bounds.max.to_vec2());
            let inner = Rect::from_min_max(
                pos2(
                    bounds.left() + spec.insets[0],
                    bounds.top() + spec.insets[1],
                ),
                pos2(
                    bounds.right() - spec.insets[2],
                    bounds.bottom() - spec.insets[3],
                ),
            );
            if inner.width() <= 0.0 || inner.height() <= 0.0 {
                return;
            }
            let wrap_width = if spec.wrap {
                inner.width()
            } else {
                f32::INFINITY
            };
            (inner, wrap_width, None)
        }
        TextAnchor::Center(center) => (
            Rect::from_min_size(offset + center.to_vec2(), Vec2::ZERO),
            f32::INFINITY,
            Some(offset + center.to_vec2()),
        ),
    };

    let family = if spec.bold {
        fonts::document_strong_family()
    } else {
        fonts::document_family()
    };
    let mut job = LayoutJob {
        wrap: TextWrapping {
            max_width: wrap_width,
            ..Default::default()
        },
        ..Default::default()
    };
    job.append(
        &spec.text,
        0.0,
        TextFormat {
            font_id: FontId::new(spec.font_size, family),
            line_height: Some(spec.font_size * 1.2),
            color: spec.color,
            italics: spec.italic,
            underline: if spec.underline {
                Stroke::new((spec.font_size * 0.06).max(0.5), spec.color)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        },
    );
    let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
    let size = galley.size();
    let position = if let Some(anchor) = anchor {
        anchor - size / 2.0
    } else {
        let x = match spec.align {
            HAlign::Left => inner.left(),
            HAlign::Center => inner.center().x - size.x / 2.0,
            HAlign::Right => inner.right() - size.x,
        };
        let y = match spec.valign {
            VAlign::Top => inner.top(),
            VAlign::Middle => inner.center().y - size.y / 2.0,
            VAlign::Bottom => inner.bottom() - size.y,
        };
        pos2(x, y)
    };

    if let Some(bg) = spec.background {
        if bg != Color32::TRANSPARENT {
            let rect = Rect::from_min_size(position, size).expand(spec.background_pad);
            let mut points = rounded_rect_points(rect, 2.0);
            if let Some(rotation) = spec.rotation {
                let pivot = offset + rotation.center.to_vec2();
                for point in &mut points {
                    *point = rotate_point(*point, pivot, rotation.angle);
                }
            }
            painter.add(Shape::Path(egui::epaint::PathShape {
                points,
                closed: true,
                fill: bg,
                stroke: egui::epaint::PathStroke::NONE,
            }));
        }
    }

    let mut text = TextShape::new(position, galley, spec.color);
    if let Some(rotation) = spec.rotation {
        let pivot = offset + rotation.center.to_vec2();
        text.pos = rotate_point(text.pos, pivot, rotation.angle);
        text.angle = rotation.angle;
    }
    painter.add(Shape::Text(text));
}

fn rotate_point(point: Pos2, pivot: Pos2, angle: f32) -> Pos2 {
    let (sin, cos) = angle.sin_cos();
    let offset = point - pivot;
    pos2(
        pivot.x + offset.x * cos - offset.y * sin,
        pivot.y + offset.x * sin + offset.y * cos,
    )
}

fn build_marker(
    marker: Marker,
    points: &[Pos2],
    at_start: bool,
    size: f32,
    stroke_width: f32,
    color: Color32,
) -> Option<(Vec<PathSpec>, Pos2)> {
    if marker == Marker::None || points.len() < 2 || color == Color32::TRANSPARENT {
        return None;
    }
    let (tip, previous) = if at_start {
        (points[0], points[1])
    } else {
        (points[points.len() - 1], points[points.len() - 2])
    };
    let delta = tip - previous;
    let length = delta.length();
    if length <= f32::EPSILON {
        return None;
    }
    let unit = delta / length;
    let normal = vec2(-unit.y, unit.x);
    let mut shapes = Vec::new();
    let endpoint;

    match marker {
        Marker::Classic | Marker::Block | Marker::Diamond => {
            let offset = unit * stroke_width * 1.118;
            let forward = unit * (size + stroke_width);
            let point = tip - offset;
            let back = if marker == Marker::Diamond {
                1.0
            } else if marker == Marker::Classic {
                0.75
            } else {
                1.0
            };
            endpoint = tip - forward * back - offset;
            let (w1, w2, mid) = if marker == Marker::Diamond {
                (
                    point - forward / 2.0 + normal * (size / 2.0),
                    point - forward / 2.0 - normal * (size / 2.0),
                    point - forward,
                )
            } else {
                (
                    point - forward + normal * (size / 2.0),
                    point - forward - normal * (size / 2.0),
                    point - forward * 0.75,
                )
            };
            let path = if marker == Marker::Classic || marker == Marker::Diamond {
                vec![point, w1, mid, w2]
            } else {
                vec![point, w1, w2]
            };
            shapes.push(PathSpec {
                points: path,
                closed: true,
                fill: Some(color),
                mesh: false,
                stroke: Some(StrokeSpec {
                    width: (stroke_width * 0.6).max(0.3),
                    color,
                    dash: None,
                }),
                rotation: None,
            });
        }
        Marker::Open => {
            let offset = unit * stroke_width * 1.118;
            let forward = unit * (size + stroke_width);
            let point = tip - offset;
            endpoint = tip - offset * 2.0;
            let w1 = point - forward + normal * (size / 2.0);
            let w2 = point - forward - normal * (size / 2.0);
            let stroke = StrokeSpec {
                width: stroke_width,
                color,
                dash: None,
            };
            shapes.push(PathSpec {
                points: vec![w1, point],
                closed: false,
                fill: None,
                mesh: false,
                stroke: Some(stroke.clone()),
                rotation: None,
            });
            shapes.push(PathSpec {
                points: vec![w2, point],
                closed: false,
                fill: None,
                mesh: false,
                stroke: Some(stroke.clone()),
                rotation: None,
            });
        }
        Marker::Oval => {
            let radius = size / 2.0;
            let center = tip - unit * radius;
            endpoint = center - unit * radius;
            shapes.push(PathSpec {
                points: ellipse_points(Rect::from_center_size(center, Vec2::splat(size))),
                closed: true,
                fill: Some(color),
                mesh: false,
                stroke: None,
                rotation: None,
            });
        }
        Marker::None => unreachable!(),
    }

    Some((shapes, endpoint))
}

fn rounded_radius(rect: Rect, style: &Style) -> f32 {
    if !style.rounded {
        return 0.0;
    }
    if style.absolute_arc_size {
        (style.arc_size / 2.0)
            .min(rect.width() / 2.0)
            .min(rect.height() / 2.0)
    } else {
        let factor = (style.arc_size / 100.0).max(0.0);
        (rect.width() * factor).min(rect.height() * factor)
    }
}

pub(crate) fn rounded_rect_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    let radius = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    if radius <= 0.01 {
        return vec![
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
    }
    let mut points = Vec::with_capacity(34);
    points.push(pos2(rect.left() + radius, rect.top()));
    let corners = [
        (
            pos2(rect.right() - radius, rect.top() + radius),
            -std::f32::consts::FRAC_PI_2,
        ),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (
            pos2(rect.left() + radius, rect.bottom() - radius),
            std::f32::consts::FRAC_PI_2,
        ),
        (
            pos2(rect.left() + radius, rect.top() + radius),
            std::f32::consts::PI,
        ),
    ];
    for (center, start) in corners {
        for step in 0..=6 {
            let angle = start + step as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
            let point = center + vec2(radius * angle.cos(), radius * angle.sin());
            push_distinct(&mut points, point);
        }
    }
    points
}

fn ellipse_points(rect: Rect) -> Vec<Pos2> {
    let center = rect.center();
    let radius = rect.size() / 2.0;
    let mut points = Vec::with_capacity(48);
    for step in 0..48 {
        let angle = step as f32 / 48.0 * std::f32::consts::TAU;
        points.push(center + vec2(radius.x * angle.cos(), radius.y * angle.sin()));
    }
    points
}

fn shape_outline(kind: ShapeKind, rect: Rect, style: &Style, scale: f32) -> Vec<Pos2> {
    match kind {
        ShapeKind::Rect
        | ShapeKind::Text
        | ShapeKind::Image
        | ShapeKind::Group
        | ShapeKind::Line => rounded_rect_points(rect, rounded_radius(rect, style)),
        ShapeKind::Ellipse | ShapeKind::DoubleEllipse => ellipse_points(rect),
        ShapeKind::Rhombus => vec![
            pos2(rect.center().x, rect.top()),
            pos2(rect.right(), rect.center().y),
            pos2(rect.center().x, rect.bottom()),
            pos2(rect.left(), rect.center().y),
        ],
        ShapeKind::Triangle => match style.direction {
            Direction::East => vec![
                rect.left_top(),
                pos2(rect.right(), rect.center().y),
                rect.left_bottom(),
            ],
            Direction::West => vec![
                rect.right_top(),
                pos2(rect.left(), rect.center().y),
                rect.right_bottom(),
            ],
            Direction::North => vec![
                rect.right_bottom(),
                pos2(rect.center().x, rect.top()),
                rect.left_bottom(),
            ],
            Direction::South => vec![
                rect.left_top(),
                pos2(rect.center().x, rect.bottom()),
                rect.right_top(),
            ],
        },
        ShapeKind::Hexagon => vec![
            pos2(rect.left() + rect.width() * 0.25, rect.top()),
            pos2(rect.left() + rect.width() * 0.75, rect.top()),
            pos2(rect.right(), rect.center().y),
            pos2(rect.left() + rect.width() * 0.75, rect.bottom()),
            pos2(rect.left() + rect.width() * 0.25, rect.bottom()),
            pos2(rect.left(), rect.center().y),
        ],
        ShapeKind::Parallelogram => {
            let size = rect.width() * 0.2;
            vec![
                pos2(rect.left() + size, rect.top()),
                rect.right_top(),
                pos2(rect.right() - size, rect.bottom()),
                rect.left_bottom(),
            ]
        }
        ShapeKind::Document => {
            let mut points = vec![
                rect.left_top(),
                rect.right_top(),
                pos2(rect.right(), rect.top() + rect.height() * 0.85),
            ];
            sample_quad(
                &mut points,
                pos2(rect.right(), rect.top() + rect.height() * 0.85),
                pos2(rect.right() - rect.width() * 0.25, rect.bottom()),
                pos2(rect.center().x, rect.top() + rect.height() * 0.9),
                6,
            );
            sample_quad(
                &mut points,
                pos2(rect.center().x, rect.top() + rect.height() * 0.9),
                pos2(rect.left() + rect.width() * 0.25, rect.bottom()),
                pos2(rect.left(), rect.top() + rect.height() * 0.85),
                6,
            );
            points
        }
        ShapeKind::Cylinder => {
            let dy = (rect.height() / 5.0).min(40.0 * scale);
            let mut points = Vec::with_capacity(28);
            let left = rect.left();
            let right = rect.right();
            let top = rect.top();
            let bottom = rect.bottom();
            sample_cubic(
                &mut points,
                pos2(left, top + dy),
                pos2(left, top - dy / 3.0),
                pos2(right, top - dy / 3.0),
                pos2(right, top + dy),
                8,
            );
            points.push(pos2(right, bottom - dy));
            sample_cubic(
                &mut points,
                pos2(right, bottom - dy),
                pos2(right, bottom + dy / 3.0),
                pos2(left, bottom + dy / 3.0),
                pos2(left, bottom - dy),
                8,
            );
            points
        }
        ShapeKind::Cloud => {
            let mut points = Vec::new();
            let p = |x: f32, y: f32| {
                pos2(
                    rect.left() + rect.width() * x,
                    rect.top() + rect.height() * y,
                )
            };
            sample_cubic(
                &mut points,
                p(0.25, 0.25),
                p(0.05, 0.25),
                p(0.0, 0.5),
                p(0.16, 0.55),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.16, 0.55),
                p(0.0, 0.66),
                p(0.18, 0.9),
                p(0.31, 0.8),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.31, 0.8),
                p(0.4, 1.0),
                p(0.7, 1.0),
                p(0.8, 0.8),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.8, 0.8),
                p(1.0, 0.8),
                p(1.0, 0.6),
                p(0.875, 0.5),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.875, 0.5),
                p(1.0, 0.3),
                p(0.8, 0.1),
                p(0.625, 0.2),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.625, 0.2),
                p(0.5, 0.05),
                p(0.3, 0.05),
                p(0.25, 0.25),
                6,
            );
            points
        }
        ShapeKind::Actor => {
            let mut points = Vec::new();
            let p = |x: f32, y: f32| {
                pos2(
                    rect.left() + rect.width() * x,
                    rect.top() + rect.height() * y,
                )
            };
            points.push(p(0.0, 1.0));
            sample_cubic(
                &mut points,
                p(0.0, 1.0),
                p(0.0, 0.6),
                p(0.0, 0.4),
                p(0.5, 0.4),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.5, 0.4),
                p(0.1667, 0.4),
                p(0.1667, 0.0),
                p(0.5, 0.0),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.5, 0.0),
                p(0.8333, 0.0),
                p(0.8333, 0.4),
                p(0.5, 0.4),
                6,
            );
            sample_cubic(
                &mut points,
                p(0.5, 0.4),
                p(1.0, 0.4),
                p(1.0, 0.6),
                p(1.0, 1.0),
                6,
            );
            points
        }
        ShapeKind::Swimlane => rounded_rect_points(rect, rounded_radius(rect, style)),
    }
}

fn sample_cubic(out: &mut Vec<Pos2>, p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, steps: usize) {
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let mt = 1.0 - t;
        let point = (p0.to_vec2() * (mt * mt * mt)
            + p1.to_vec2() * (3.0 * mt * mt * t)
            + p2.to_vec2() * (3.0 * mt * t * t)
            + p3.to_vec2() * (t * t * t))
            .to_pos2();
        push_distinct(out, point);
    }
}

fn sample_quad(out: &mut Vec<Pos2>, p0: Pos2, p1: Pos2, p2: Pos2, steps: usize) {
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let mt = 1.0 - t;
        let point =
            (p0.to_vec2() * (mt * mt) + p1.to_vec2() * (2.0 * mt * t) + p2.to_vec2() * (t * t))
                .to_pos2();
        push_distinct(out, point);
    }
}

fn sample_curved(points: &[Pos2]) -> Vec<Pos2> {
    let mut out = Vec::new();
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    out.push(points[0]);
    for index in 1..n - 2 {
        let p0 = points[index];
        let p1 = points[index + 1];
        let mid = pos2((p0.x + p1.x) / 2.0, (p0.y + p1.y) / 2.0);
        sample_quad(&mut out, points[index - 1], p0, mid, 6);
    }
    sample_quad(&mut out, points[n - 3], points[n - 2], points[n - 1], 8);
    out
}

fn round_polyline(points: &[Pos2], radius: f32) -> Vec<Pos2> {
    if points.len() < 3 || radius <= 0.1 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 4);
    out.push(points[0]);
    for index in 1..points.len() - 1 {
        let prev = points[index - 1];
        let current = points[index];
        let next = points[index + 1];
        let back = prev - current;
        let forward = next - current;
        let back_len = back.length();
        let forward_len = forward.length();
        if back_len <= f32::EPSILON || forward_len <= f32::EPSILON {
            continue;
        }
        let r = radius.min(back_len / 2.0).min(forward_len / 2.0);
        let start = current + back / back_len * r;
        let end = current + forward / forward_len * r;
        push_distinct(&mut out, start);
        sample_quad(&mut out, start, current, end, 6);
    }
    push_distinct(&mut out, points[points.len() - 1]);
    out
}

fn with_alpha(color: Color32, factor: f32) -> Color32 {
    if factor >= 0.999 {
        return color;
    }
    color.gamma_multiply(factor.clamp(0.0, 1.0))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn vertex_rects(diagram: &Diagram) -> Vec<Rect> {
        diagram
            .cells
            .iter()
            .filter_map(|cell| match cell {
                DrawCell::Vertex(vertex) => Some(vertex.rect),
                _ => None,
            })
            .collect()
    }

    fn edge_points(diagram: &Diagram) -> Vec<Pos2> {
        diagram
            .cells
            .iter()
            .find_map(|cell| match cell {
                DrawCell::Edge(edge) => Some(edge.points.clone()),
                _ => None,
            })
            .expect("edge")
    }

    #[test]
    fn detects_only_drawio_fences() {
        let source = "```drawio\n<mxGraphModel><root/></mxGraphModel>\n```";
        assert_eq!(
            block_xml(source).as_deref(),
            Some("<mxGraphModel><root/></mxGraphModel>")
        );
        assert!(block_xml("~~~draw.io\n<mxGraphModel/>\n~~~").is_some());
        assert!(block_xml("```rust\nfn main() {}\n```").is_none());
        assert!(block_xml("```drawio\n\n```").is_none());
        assert!(block_xml("plain text").is_none());
    }

    #[test]
    fn parses_vertices_edges_and_drawio_defaults() {
        let xml = r#"<mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="Hello" style="" vertex="1" parent="1">
                <mxGeometry x="10" y="20" width="100" height="40" as="geometry"/>
            </mxCell>
            <mxCell id="b" value="World" style="ellipse;fillColor=#DAE8FC;strokeColor=none;" vertex="1" parent="1">
                <mxGeometry x="300" y="20" width="80" height="80" as="geometry"/>
            </mxCell>
            <mxCell id="e" style="edgeStyle=orthogonalEdgeStyle;html=1;endArrow=classic;" edge="1" parent="1" source="a" target="b">
                <mxGeometry relative="1" as="geometry"/>
            </mxCell>
        </root></mxGraphModel>"#;
        let diagram = parse(xml).expect("diagram");
        let rects = vertex_rects(&diagram);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].min, pos2(10.0, 20.0));
        assert_eq!(rects[0].size(), vec2(100.0, 40.0));

        let first = match &diagram.cells[0] {
            DrawCell::Vertex(vertex) => vertex,
            _ => panic!("vertex"),
        };
        assert_eq!(first.shape, ShapeKind::Rect);
        assert_eq!(first.style.fill, Some(Color32::WHITE));
        assert_eq!(first.style.stroke, Some(Color32::BLACK));
        assert_eq!(first.style.font_size, 12.0);
        assert_eq!(first.label, "Hello");

        let second = match &diagram.cells[1] {
            DrawCell::Vertex(vertex) => vertex,
            _ => panic!("vertex"),
        };
        assert_eq!(second.shape, ShapeKind::Ellipse);
        assert_eq!(second.style.fill, Some(Color32::from_rgb(0xDA, 0xE8, 0xFC)));
        assert_eq!(second.style.stroke, None);

        let points = edge_points(&diagram);
        assert_eq!(points.first(), Some(&pos2(110.0, 40.0)));
        assert_eq!(points.last(), Some(&pos2(300.0, 60.0)));
        for pair in points.windows(2) {
            let dx = (pair[0].x - pair[1].x).abs();
            let dy = (pair[0].y - pair[1].y).abs();
            assert!(dx < 0.01 || dy < 0.01, "segment {pair:?} is diagonal");
        }

        let edge = match diagram.cells.last().expect("edge") {
            DrawCell::Edge(edge) => edge,
            _ => panic!("edge"),
        };
        assert_eq!(edge.style.end_marker, Marker::Classic);
        assert_eq!(edge.style.start_marker, Marker::None);
        assert_eq!(edge.style.route, EdgeRoute::Orthogonal);
    }

    #[test]
    fn relative_children_follow_the_group_origin() {
        let xml = r#"<mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="g" style="group" vertex="1" parent="1">
                <mxGeometry x="100" y="50" width="200" height="100" as="geometry"/>
            </mxCell>
            <mxCell id="c" value="child" style="text;" vertex="1" parent="g">
                <mxGeometry x="10" y="20" width="30" height="20" as="geometry"/>
            </mxCell>
        </root></mxGraphModel>"#;
        let diagram = parse(xml).expect("diagram");
        let rects = vertex_rects(&diagram);
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].min, pos2(110.0, 70.0));
    }

    #[test]
    fn html_labels_are_flattened() {
        let xml = r#"<mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="&lt;b&gt;Hi&lt;/b&gt;&lt;br&gt;there &amp;amp; back" style="html=1;" vertex="1" parent="1">
                <mxGeometry x="0" y="0" width="120" height="40" as="geometry"/>
            </mxCell>
        </root></mxGraphModel>"#;
        let diagram = parse(xml).expect("diagram");
        let vertex = match &diagram.cells[0] {
            DrawCell::Vertex(vertex) => vertex,
            _ => panic!("vertex"),
        };
        assert_eq!(vertex.label, "Hi\nthere & back");
    }

    #[test]
    fn inflates_compressed_mxfile_pages() {
        let payload = "rZTLcoMwDEW/hj3BnQzbQEhXXfEFLlaNpwYzQgmkX18Tm9eQ9DGTDYOudIU4MgQsrfpX5E35ZgToIApFH7BjEEVxGNrrIFydsB8FiUo4aTcLufoCL/qyhktYlLEsYCkaQ+6u6lPQw/PGXs51epDdjT0RavqLgTvDheuznyInjuTUlq7aq2jOtYDBtAtY0pWKIG94MWQ7i8VqJVXapz+U1qnRBm9edjxk8Sm1ektoPmGR2adxltjREj8FIEH/8E1mPnYXYCogvNqSaRHOMa3BhZ0SVHr/qJWgZEnrOt66WE6NZ2r2xoO7D/F9AzGrxQah9aimhd/xPQEG269pROEdHC93cMRPwAEbHNJsaQgJuQ8NUmmkqbnOZjVZH7kFH6jFAdF0Niw0b1tVTNCGrj8js0OYMxawOv72yEugxTK3YBE0J3VZd/8HJRvOX/Utt/idsOwb";
        let xml = format!(
            r#"<mxfile host="app.diagrams.net"><diagram id="page-1" name="Page-1">{payload}</diagram></mxfile>"#
        );
        let diagram = parse(&xml).expect("compressed diagram");
        let rects = vertex_rects(&diagram);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].min, pos2(80.0, 60.0));
        let edge = match diagram.cells.last().expect("edge") {
            DrawCell::Edge(edge) => edge,
            _ => panic!("edge"),
        };
        assert_eq!(edge.label, "go");
        assert!(!edge.points.is_empty());
    }

    #[test]
    fn self_loops_route_outside_the_shape() {
        let xml = r#"<mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="Loop" style="rounded=0;whiteSpace=wrap;html=1;" vertex="1" parent="1">
                <mxGeometry x="100" y="100" width="120" height="60" as="geometry"/>
            </mxCell>
            <mxCell id="e" style="edgeStyle=orthogonalEdgeStyle;html=1;exitX=1;exitY=0.5;entryX=0.5;entryY=0;" edge="1" parent="1" source="a" target="a">
                <mxGeometry relative="1" as="geometry"/>
            </mxCell>
        </root></mxGraphModel>"#;
        let diagram = parse(xml).expect("diagram");
        let points = edge_points(&diagram);
        for point in &points {
            assert!(
                point.x >= 100.0 && point.y <= 160.0,
                "point {point:?} left the loop area"
            );
        }
        assert!(points.iter().any(|point| point.x > 220.0));
        for pair in points.windows(2) {
            let dx = (pair[0].x - pair[1].x).abs();
            let dy = (pair[0].y - pair[1].y).abs();
            assert!(dx < 0.01 || dy < 0.01, "segment {pair:?} is diagonal");
        }
    }

    #[test]
    fn straight_edges_pick_perimeter_points() {
        let xml = r#"<mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" style="ellipse;" vertex="1" parent="1">
                <mxGeometry x="0" y="0" width="100" height="100" as="geometry"/>
            </mxCell>
            <mxCell id="b" style="" vertex="1" parent="1">
                <mxGeometry x="300" y="0" width="100" height="100" as="geometry"/>
            </mxCell>
            <mxCell id="e" style="" edge="1" parent="1" source="a" target="b">
                <mxGeometry relative="1" as="geometry"/>
            </mxCell>
        </root></mxGraphModel>"#;
        let diagram = parse(xml).expect("diagram");
        let points = edge_points(&diagram);
        assert_eq!(points.first(), Some(&pos2(100.0, 50.0)));
        assert_eq!(points.last(), Some(&pos2(300.0, 50.0)));
    }

    #[test]
    fn malformed_diagrams_are_rejected_without_panicking() {
        let samples = [
            "",
            "not xml at all",
            "<mxGraphModel>",
            "<mxGraphModel><root></root></mxGraphModel>",
            "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\" vertex=\"1\"><mxGeometry x=\"NaN\" y=\"Infinity\" width=\"-10\" height=\"-10\" as=\"geometry\"/></mxCell></root></mxGraphModel>",
            "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" source=\"a\" target=\"b\" edge=\"1\" parent=\"0\"/><mxCell id=\"2\" source=\"b\" target=\"a\" edge=\"1\" parent=\"0\"/></root></mxGraphModel>",
            "<mxfile><diagram>!!!!not base64!!!!</diagram></mxfile>",
            "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" style=\"shape=;fillColor=#;-;-;whiteSpace=wrap\" vertex=\"1\" parent=\"0\" value=\"\u{0}\"/></root></mxGraphModel>",
        ];
        for sample in samples {
            let _ = parse(sample);
        }
    }

    #[test]
    fn gigantic_or_deeply_nested_diagrams_do_not_panic() {
        let oversized = format!(
            "<mxGraphModel><root>{}</root></mxGraphModel>",
            " ".repeat(MAX_XML_BYTES + 16)
        );
        assert!(parse(&oversized).is_err());

        let mut nested = String::from("<mxGraphModel><root>");
        nested.push_str(&"<object>".repeat(2_000));
        nested.push_str(&"</object>".repeat(2_000));
        nested.push_str("</root></mxGraphModel>");
        let _ = parse(&nested);
    }

    #[test]
    fn rendering_extreme_geometry_does_not_panic() {
        let xml = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" value="box" style="whiteSpace=wrap;html=1;" vertex="1" parent="1"><mxGeometry x="1e30" y="-1e30" width="1e30" height="1e30" as="geometry"/></mxCell><mxCell id="3" value="edge" edge="1" parent="1" source="2" target="2"><mxGeometry relative="1" as="geometry"/></mxCell></root></mxGraphModel>"#;
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = crate::theme::Palette::light();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 500.0),
            )),
            ..Default::default()
        };
        let _ = context.run_ui(raw, |ui| {
            if let Ok(diagram) = parse(xml) {
                let _ = show(ui, &diagram, 400.0, &palette, egui::Sense::click());
            }
        });
    }
}
