use eframe::egui::Color32;

use crate::document::BlockKind;

pub const PAGE_WIDTH_PT: f32 = 595.28;
pub const PAGE_HEIGHT_PT: f32 = 841.89;
pub const MARGIN_X_PT: f32 = 62.0;
pub const MARGIN_TOP_PT: f32 = 68.0;
pub const MARGIN_BOTTOM_PT: f32 = 70.0;
pub const TEXT_WIDTH_PT: f32 = PAGE_WIDTH_PT - 2.0 * MARGIN_X_PT;

pub const BODY_PT: f32 = 10.5;
pub const CODE_PT: f32 = 9.0;
pub const HEADING_PT: [f32; 6] = [25.0, 19.0, 15.5, 13.5, 12.0, 11.0];
pub const BODY_LINE_HEIGHT: f32 = 1.72;
pub const HEADING_LINE_HEIGHT: f32 = 1.52;
pub const CODE_LINE_HEIGHT: f32 = 1.55;
pub const INLINE_CODE_SCALE: f32 = 0.92;

pub const BODY_PX: f32 = 14.0;
pub const CODE_PX: f32 = 12.0;
pub const HEADING_PX: [f32; 6] = [33.0, 25.5, 20.5, 18.0, 16.0, 14.5];
pub const TEXT_WIDTH_PX: f32 = 628.0;

pub const PARAGRAPH_GAP_PT: f32 = 8.5;
pub const HEADING_GAP_PT: [f32; 6] = [12.0, 9.0, 7.0, 5.0, 5.0, 5.0];
pub const LIST_GAP_PT: f32 = 8.0;
pub const QUOTE_GAP_PT: f32 = 10.0;
pub const CODE_GAP_PT: f32 = 12.0;
pub const TABLE_GAP_PT: f32 = 12.0;
pub const RULE_GAP_PT: f32 = 14.0;

pub const LIST_MARKER_GUTTER_PT: f32 = 14.0;
pub const LIST_MARKER_GAP_PT: f32 = 4.0;
pub const TABLE_PAD_X_PT: f32 = 6.0;
pub const TABLE_PAD_Y_PT: f32 = 5.0;
pub const TABLE_CELL_SCALE: f32 = 0.94;
pub const CODE_PAD_PT: f32 = 8.0;
pub const QUOTE_INDENT_PT: f32 = 16.0;
pub const QUOTE_BAR_PT: f32 = 2.6;
pub const IMAGE_GAP_PT: f32 = 8.0;

pub const TEXT: [u8; 3] = [0x1F, 0x23, 0x28];
pub const MUTED: [u8; 3] = [0x5C, 0x66, 0x70];
pub const LINK: [u8; 3] = [0x09, 0x69, 0xDA];
pub const CODE_BG: [u8; 3] = [0xF3, 0xF5, 0xF7];
pub const INLINE_CODE_BG: [u8; 3] = [0xEC, 0xEF, 0xF2];
pub const QUOTE_BAR: [u8; 3] = [0xD0, 0xD7, 0xDE];
pub const RULE: [u8; 3] = [0xDA, 0xE0, 0xE6];
pub const TABLE_HEADER_BG: [u8; 3] = [0xF6, 0xF8, 0xFA];
pub const TABLE_BORDER: [u8; 3] = [0xE1, 0xE6, 0xEB];
pub const CHECK_BORDER: [u8; 3] = [0x8C, 0x95, 0x9F];
pub const CHECK: [u8; 3] = [0x09, 0x69, 0xDA];
pub const CODE_TEXT: [u8; 3] = [0x24, 0x29, 0x2F];

pub fn px(pt: f32) -> f32 {
    pt * 96.0 / 72.0
}

pub const fn rgb_f32(rgb: [u8; 3]) -> [f32; 3] {
    [
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    ]
}

pub fn color32(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

pub fn heading_pt(level: u8) -> f32 {
    HEADING_PT[usize::from(level.saturating_sub(1)).min(HEADING_PT.len() - 1)]
}

pub fn gap_after_pt(kind: &BlockKind) -> f32 {
    match kind {
        BlockKind::Paragraph => PARAGRAPH_GAP_PT,
        BlockKind::Heading(level) => {
            HEADING_GAP_PT[usize::from(level.saturating_sub(1)).min(HEADING_GAP_PT.len() - 1)]
        }
        BlockKind::List => LIST_GAP_PT,
        BlockKind::Quote => QUOTE_GAP_PT,
        BlockKind::Code | BlockKind::Math => CODE_GAP_PT,
        BlockKind::Table => TABLE_GAP_PT,
        BlockKind::Rule => RULE_GAP_PT,
        _ => PARAGRAPH_GAP_PT,
    }
}

pub fn gap_after_px(kind: &BlockKind) -> f32 {
    px(gap_after_pt(kind))
}
