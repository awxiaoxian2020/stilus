use eframe::egui::{pos2, vec2, Color32, Pos2, Rect};
use pulldown_cmark::Alignment;

use super::{
    Ctx, Fonts, Layout, Op, PathStrokeOp, Rgb, CODE_SIZE, FONT_SANS, FONT_SANS_BOLD, MARGIN_BOTTOM,
    MARGIN_TOP, MUTED_COLOR, PAGE_H,
};
use crate::drawio::{self, DisplayItem, PathSpec, TextAnchor, TextSpec};

const DIAGRAM_PAD: f32 = 8.0;
const DIAGRAM_GAP: f32 = 10.0;

impl Layout<'_> {
    pub(super) fn render_drawio_block(&mut self, xml: &str, ctx: Ctx) {
        let diagram = match drawio::parse(xml) {
            Ok(diagram) => diagram,
            Err(err) => {
                let message = crate::tf!(
                    "draw.io 图表渲染失败：{}",
                    "draw.io diagram could not be rendered: {}",
                    err
                );
                let lines = self.text_lines(&message, CODE_SIZE, MUTED_COLOR, ctx.width);
                let height: f32 = lines.iter().map(|line| line.height()).sum();
                self.ensure_space(height + 4.0);
                if !self.limit_hit {
                    self.draw_lines(&lines, ctx.x, ctx.width, Alignment::Left);
                }
                return;
            }
        };
        let bounds = diagram.bounds();
        let available_width = (ctx.width - 2.0 * DIAGRAM_PAD).max(24.0);
        let available_height =
            PAGE_H - MARGIN_TOP - MARGIN_BOTTOM - 2.0 * DIAGRAM_PAD - DIAGRAM_GAP - 12.0;
        let scale = (available_width / bounds.width().max(1.0))
            .min(available_height / bounds.height().max(1.0))
            .min(1.0);
        let width = bounds.width() * scale + 2.0 * DIAGRAM_PAD;
        let height = bounds.height() * scale + 2.0 * DIAGRAM_PAD;
        self.ensure_space(height + DIAGRAM_GAP);
        if self.limit_hit {
            return;
        }
        let x = ctx.x + (ctx.width - width) / 2.0;
        let top = self.y;
        let bottom = top - height;
        let backdrop = diagram.background();
        let canvas = drawio::rounded_rect_points(
            Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height)),
            6.0,
        );
        let canvas_points: Vec<(f32, f32)> = canvas
            .iter()
            .map(|point| (x + point.x, top - point.y))
            .collect();
        self.ops().push(Op::Path {
            points: canvas_points.clone(),
            closed: true,
            fill: Some(blend_color(backdrop, Color32::WHITE)),
            stroke: None,
        });
        self.ops().push(Op::Path {
            points: canvas_points,
            closed: true,
            fill: None,
            stroke: Some(PathStrokeOp {
                width: 0.6,
                color: Rgb(crate::doc_style::rgb_f32(crate::doc_style::TABLE_BORDER)),
                dash: None,
            }),
        });

        let content_x = x + DIAGRAM_PAD;
        let content_top = top - DIAGRAM_PAD;
        for item in diagram.display_items(scale) {
            match item {
                DisplayItem::Path(path) => {
                    push_diagram_path(self, &path, content_x, content_top, backdrop)
                }
                DisplayItem::Text(text) => {
                    push_diagram_text(self, &text, content_x, content_top, backdrop)
                }
            }
        }
        self.y = bottom - DIAGRAM_GAP;
    }
}

fn push_diagram_path(
    layout: &mut Layout<'_>,
    path: &PathSpec,
    x0: f32,
    top: f32,
    backdrop: Color32,
) {
    if path.points.is_empty() {
        return;
    }
    let mut display = path.points.clone();
    if let Some(rotation) = path.rotation {
        for point in &mut display {
            *point = rotate_point(*point, rotation.center, rotation.angle);
        }
    }
    let points: Vec<(f32, f32)> = display
        .iter()
        .map(|point| (x0 + point.x, top - point.y))
        .collect();
    let fill = path.fill.map(|color| blend_color(color, backdrop));
    let stroke = path.stroke.as_ref().map(|stroke| PathStrokeOp {
        width: stroke.width,
        color: blend_color(stroke.color, backdrop),
        dash: stroke.dash,
    });
    layout.ops().push(Op::Path {
        points,
        closed: path.closed,
        fill,
        stroke,
    });
}

struct LabelLine {
    text: String,
    width: f32,
}

fn push_diagram_text(
    layout: &mut Layout<'_>,
    spec: &TextSpec,
    x0: f32,
    top: f32,
    backdrop: Color32,
) {
    if spec.text.is_empty() {
        return;
    }
    let color = blend_color(spec.color, backdrop);
    let primary = if spec.bold { FONT_SANS_BOLD } else { FONT_SANS };
    let (inner, center, wrap_width) = match spec.anchor {
        TextAnchor::Bounds(bounds) => {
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
            (Some(inner), None, wrap_width)
        }
        TextAnchor::Center(center) => (None, Some(center), f32::INFINITY),
    };
    let lines = layout_lines(
        layout.fonts,
        primary,
        &spec.text,
        spec.font_size,
        wrap_width,
    );
    if lines.is_empty() {
        return;
    }
    let line_height = (spec.font_size * 1.2).round().max(spec.font_size);
    let text_height = spec.font_size + (lines.len() as f32 - 1.0) * line_height;
    let max_width = lines.iter().map(|line| line.width).fold(0.0_f32, f32::max);
    let (block_x, block_top) = if let Some(center) = center {
        (center.x - max_width / 2.0, center.y - text_height / 2.0)
    } else if let Some(inner) = inner {
        let x = match spec.align {
            drawio::HAlign::Left => inner.left(),
            drawio::HAlign::Center => inner.center().x - max_width / 2.0,
            drawio::HAlign::Right => inner.right() - max_width,
        };
        let y = match spec.valign {
            drawio::VAlign::Top => inner.top(),
            drawio::VAlign::Middle => inner.center().y - text_height / 2.0,
            drawio::VAlign::Bottom => inner.bottom() - text_height,
        };
        (x, y)
    } else {
        return;
    };

    if let Some(background) = spec.background {
        if background != Color32::TRANSPARENT {
            let rect = Rect::from_min_size(
                pos2(block_x, block_top + spec.font_size * 0.08),
                vec2(max_width, text_height + spec.font_size * 0.12),
            )
            .expand(spec.background_pad);
            let mut points = drawio::rounded_rect_points(rect, 2.0);
            if let Some(rotation) = spec.rotation {
                for point in &mut points {
                    *point = rotate_point(*point, rotation.center, rotation.angle);
                }
            }
            let points: Vec<(f32, f32)> = points
                .iter()
                .map(|point| (x0 + point.x, top - point.y))
                .collect();
            layout.ops().push(Op::Path {
                points,
                closed: true,
                fill: Some(blend_color(background, backdrop)),
                stroke: None,
            });
        }
    }

    if let Some(rotation) = spec.rotation {
        let pivot_x = x0 + rotation.center.x;
        let pivot_y = top - rotation.center.y;
        let angle = -rotation.angle;
        let (sin, cos) = angle.sin_cos();
        let e = pivot_x - cos * pivot_x + sin * pivot_y;
        let f = pivot_y - sin * pivot_x - cos * pivot_y;
        layout.ops().push(Op::SaveState);
        layout
            .ops()
            .push(Op::Transform([cos, sin, -sin, cos, e, f]));
    }

    for (index, line) in lines.iter().enumerate() {
        if line.text.is_empty() {
            continue;
        }
        let line_x = match spec.align {
            drawio::HAlign::Left => block_x,
            drawio::HAlign::Center => block_x + (max_width - line.width) / 2.0,
            drawio::HAlign::Right => block_x + max_width - line.width,
        };
        let baseline = top - (block_top + spec.font_size * 0.98 + index as f32 * line_height);
        let run = layout
            .fonts
            .shape_mixed(primary, &line.text, spec.font_size);
        layout.mark_run(&run);
        layout.emit_run(
            &run,
            spec.font_size,
            color,
            spec.italic,
            x0 + line_x,
            baseline,
        );
        if spec.underline {
            layout.ops().push(Op::Line {
                x1: x0 + line_x,
                y1: baseline - spec.font_size * 0.12,
                x2: x0 + line_x + line.width,
                y2: baseline - spec.font_size * 0.12,
                width: (spec.font_size * 0.06).max(0.5),
                color,
            });
        }
    }

    if spec.rotation.is_some() {
        layout.ops().push(Op::RestoreState);
    }
}

fn layout_lines(
    fonts: &Fonts,
    primary: usize,
    text: &str,
    size: f32,
    wrap_width: f32,
) -> Vec<LabelLine> {
    let mut lines: Vec<LabelLine> = Vec::new();
    for paragraph in text.split('\n') {
        if !wrap_width.is_finite() || wrap_width <= 0.0 {
            push_line(fonts, primary, &mut lines, paragraph, size);
            continue;
        }
        let mut current = String::new();
        let mut current_width = 0.0;
        for unit in paragraph.split_inclusive(' ') {
            let unit_width = measure(fonts, primary, unit, size);
            if !current.is_empty() && current_width + unit_width > wrap_width {
                flush_line(fonts, primary, &mut lines, &mut current, size);
                current_width = 0.0;
            }
            if current.is_empty() && unit_width > wrap_width {
                for ch in unit.chars() {
                    let ch_width = measure(fonts, primary, &ch.to_string(), size);
                    if !current.is_empty() && current_width + ch_width > wrap_width {
                        flush_line(fonts, primary, &mut lines, &mut current, size);
                        current_width = 0.0;
                    }
                    current.push(ch);
                    current_width += ch_width;
                }
            } else {
                current.push_str(unit);
                current_width += unit_width;
            }
        }
        flush_line(fonts, primary, &mut lines, &mut current, size);
    }
    lines
}

fn flush_line(
    fonts: &Fonts,
    primary: usize,
    lines: &mut Vec<LabelLine>,
    current: &mut String,
    size: f32,
) {
    let text = current.trim_end().to_owned();
    if !text.is_empty() {
        lines.push(LabelLine {
            width: measure(fonts, primary, &text, size),
            text,
        });
    }
    current.clear();
}

fn push_line(fonts: &Fonts, primary: usize, lines: &mut Vec<LabelLine>, text: &str, size: f32) {
    let text = text.trim_end();
    if !text.is_empty() {
        lines.push(LabelLine {
            text: text.to_owned(),
            width: measure(fonts, primary, text, size),
        });
    }
}

fn measure(fonts: &Fonts, primary: usize, text: &str, size: f32) -> f32 {
    fonts.shape_mixed(primary, text, size).width
}

fn rotate_point(point: Pos2, pivot: Pos2, angle: f32) -> Pos2 {
    let (sin, cos) = angle.sin_cos();
    let offset = point - pivot;
    pos2(
        pivot.x + offset.x * cos - offset.y * sin,
        pivot.y + offset.x * sin + offset.y * cos,
    )
}

fn blend_color(color: Color32, backdrop: Color32) -> Rgb {
    let alpha = color.a() as f32 / 255.0;
    if alpha >= 0.999 {
        return Rgb([
            color.r() as f32 / 255.0,
            color.g() as f32 / 255.0,
            color.b() as f32 / 255.0,
        ]);
    }
    let mix = |foreground: u8, background: u8| {
        (foreground as f32 * alpha + background as f32 * (1.0 - alpha)) / 255.0
    };
    Rgb([
        mix(color.r(), backdrop.r()),
        mix(color.g(), backdrop.g()),
        mix(color.b(), backdrop.b()),
    ])
}
