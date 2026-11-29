#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableAlign {
    #[default]
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub aligns: Vec<TableAlign>,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn parse(source: &str) -> Option<Self> {
        let lines: Vec<&str> = source
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.trim().is_empty())
            .collect();
        if lines.len() < 2 {
            return None;
        }

        let mut header = split_row(lines[0]);
        let delimiter = split_row(lines[1]);
        if header.is_empty() || delimiter.is_empty() {
            return None;
        }
        let mut aligns = Vec::with_capacity(delimiter.len());
        for cell in &delimiter {
            aligns.push(parse_align(cell)?);
        }

        let mut rows: Vec<Vec<String>> = lines[2..].iter().map(|line| split_row(line)).collect();
        let columns = header
            .len()
            .max(aligns.len())
            .max(rows.iter().map(Vec::len).max().unwrap_or(0))
            .max(1);
        header.resize(columns, String::new());
        aligns.resize(columns, TableAlign::None);
        for row in &mut rows {
            row.resize(columns, String::new());
        }

        Some(Self {
            aligns,
            header,
            rows,
        })
    }

    pub fn column_count(&self) -> usize {
        self.header
            .len()
            .max(self.aligns.len())
            .max(self.rows.iter().map(Vec::len).max().unwrap_or(0))
            .max(1)
    }

    pub fn visual_row_count(&self) -> usize {
        self.rows.len() + 1
    }

    pub fn cell_text(&self, row: usize, col: usize) -> &str {
        if row == 0 {
            self.header.get(col).map_or("", String::as_str)
        } else {
            self.rows
                .get(row - 1)
                .and_then(|row| row.get(col))
                .map_or("", String::as_str)
        }
    }

    pub fn set_cell(&mut self, row: usize, col: usize, text: String) {
        let columns = self.column_count();
        if row == 0 {
            if self.header.len() < columns {
                self.header.resize(columns, String::new());
            }
            if let Some(cell) = self.header.get_mut(col) {
                *cell = text;
            }
        } else if let Some(row) = self.rows.get_mut(row - 1) {
            if row.len() < columns {
                row.resize(columns, String::new());
            }
            if let Some(cell) = row.get_mut(col) {
                *cell = text;
            }
        }
    }

    pub fn to_markdown(&self) -> String {
        let columns = self.column_count();
        let mut lines = Vec::with_capacity(self.rows.len() + 2);
        lines.push(format_row(&self.header, columns));
        let mut delimiter = Vec::with_capacity(columns);
        for col in 0..columns {
            delimiter.push(
                match self.aligns.get(col).copied().unwrap_or_default() {
                    TableAlign::None => "---",
                    TableAlign::Left => ":---",
                    TableAlign::Center => ":---:",
                    TableAlign::Right => "---:",
                }
                .to_owned(),
            );
        }
        lines.push(format_row(&delimiter, columns));
        for row in &self.rows {
            lines.push(format_row(row, columns));
        }
        lines.join("\n")
    }

    pub fn cell_at_byte(&self, source: &str, byte: usize) -> (usize, usize) {
        let byte = byte.min(source.len());
        let line_start = source[..byte].rfind('\n').map_or(0, |index| index + 1);
        let line_index = source[..line_start]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        let line_end = source[line_start..]
            .find('\n')
            .map_or(source.len(), |offset| line_start + offset);
        let line = &source[line_start..line_end];
        let prefix = &source[line_start..byte];
        let has_leading_pipe = line.trim_start().starts_with('|');
        let pipes = unescaped_pipes(prefix);
        let col = if has_leading_pipe {
            pipes.saturating_sub(1)
        } else {
            pipes
        };
        let row = if line_index < 2 { 0 } else { line_index - 1 };
        (
            row.min(self.visual_row_count().saturating_sub(1)),
            col.min(self.column_count().saturating_sub(1)),
        )
    }

    pub fn insert_row_after(&mut self, visual_row: usize) -> usize {
        let columns = self.column_count();
        let index = visual_row.min(self.rows.len());
        self.rows.insert(index, vec![String::new(); columns]);
        index + 1
    }

    pub fn insert_column_after(&mut self, col: usize) -> usize {
        let columns = self.column_count();
        let at = (col + 1).min(columns);
        if self.aligns.len() < columns {
            self.aligns.resize(columns, TableAlign::None);
        }
        self.aligns.insert(at, TableAlign::None);
        if self.header.len() < columns {
            self.header.resize(columns, String::new());
        }
        self.header.insert(at.min(self.header.len()), String::new());
        for row in &mut self.rows {
            if row.len() < columns {
                row.resize(columns, String::new());
            }
            row.insert(at.min(row.len()), String::new());
        }
        at
    }

    pub fn set_alignment(&mut self, col: usize, align: TableAlign) {
        let columns = self.column_count();
        if self.aligns.len() < columns {
            self.aligns.resize(columns, TableAlign::None);
        }
        if let Some(current) = self.aligns.get_mut(col) {
            *current = align;
        }
    }

    pub fn remove_row(&mut self, visual_row: usize) -> bool {
        if visual_row == 0 || visual_row > self.rows.len() {
            return false;
        }
        self.rows.remove(visual_row - 1);
        true
    }

    pub fn remove_column(&mut self, col: usize) -> bool {
        if self.column_count() <= 1 || col >= self.column_count() {
            return false;
        }
        if col < self.aligns.len() {
            self.aligns.remove(col);
        }
        if col < self.header.len() {
            self.header.remove(col);
        }
        for row in &mut self.rows {
            if col < row.len() {
                row.remove(col);
            }
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPos {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct TableEditor {
    pub table: Table,
    pub active: CellPos,
    pub buffer: String,
    pub focus_pending: bool,
    pub dirty: bool,
}

impl TableEditor {
    pub fn new(source: &str, cursor_byte: usize) -> Option<Self> {
        let table = Table::parse(source)?;
        let (row, col) = table.cell_at_byte(source, cursor_byte);
        let buffer = table.cell_text(row, col).to_owned();
        Some(Self {
            table,
            active: CellPos { row, col },
            buffer,
            focus_pending: true,
            dirty: false,
        })
    }

    pub fn sync_buffer(&mut self) {
        self.table
            .set_cell(self.active.row, self.active.col, self.buffer.clone());
    }

    pub fn commit(&mut self) {
        let trimmed = self.buffer.trim().to_owned();
        self.buffer = trimmed.clone();
        self.table
            .set_cell(self.active.row, self.active.col, trimmed);
    }

    pub fn source(&mut self) -> String {
        self.sync_buffer();
        self.table.to_markdown()
    }

    pub fn activate(&mut self, pos: CellPos) {
        self.commit();
        let max_row = self.table.visual_row_count().saturating_sub(1);
        let max_col = self.table.column_count().saturating_sub(1);
        let active = CellPos {
            row: pos.row.min(max_row),
            col: pos.col.min(max_col),
        };
        self.buffer = self.table.cell_text(active.row, active.col).to_owned();
        self.active = active;
        self.focus_pending = true;
    }

    pub fn move_next(&mut self, forward: bool) {
        self.commit();
        let columns = self.table.column_count();
        let mut row = self.active.row;
        let mut col = self.active.col;
        if forward {
            col += 1;
            if col >= columns {
                col = 0;
                row += 1;
            }
            if row >= self.table.visual_row_count() {
                row = self
                    .table
                    .insert_row_after(self.table.visual_row_count() - 1);
                self.dirty = true;
            }
        } else if col > 0 {
            col -= 1;
        } else if row > 0 {
            row -= 1;
            col = columns.saturating_sub(1);
        }
        self.activate(CellPos { row, col });
    }

    pub fn move_down(&mut self) {
        self.commit();
        let mut row = self.active.row + 1;
        if row >= self.table.visual_row_count() {
            row = self
                .table
                .insert_row_after(self.table.visual_row_count() - 1);
            self.dirty = true;
        }
        self.activate(CellPos {
            row,
            col: self.active.col,
        });
    }

    pub fn insert_row_after_active(&mut self) {
        self.commit();
        let row = self.table.insert_row_after(self.active.row);
        self.dirty = true;
        self.activate(CellPos {
            row,
            col: self.active.col,
        });
    }

    pub fn insert_column_after_active(&mut self) {
        self.commit();
        let col = self.table.insert_column_after(self.active.col);
        self.dirty = true;
        self.activate(CellPos {
            row: self.active.row,
            col,
        });
    }

    pub fn remove_active_row(&mut self) -> bool {
        if self.active.row == 0 {
            return false;
        }
        self.commit();
        if !self.table.remove_row(self.active.row) {
            return false;
        }
        self.dirty = true;
        let row = self
            .active
            .row
            .min(self.table.visual_row_count().saturating_sub(1));
        self.activate(CellPos {
            row,
            col: self.active.col,
        });
        true
    }

    pub fn remove_active_column(&mut self) -> bool {
        if self.table.column_count() <= 1 {
            return false;
        }
        self.commit();
        if !self.table.remove_column(self.active.col) {
            return false;
        }
        self.dirty = true;
        let col = self
            .active
            .col
            .min(self.table.column_count().saturating_sub(1));
        self.activate(CellPos {
            row: self.active.row,
            col,
        });
        true
    }
}

fn split_row(line: &str) -> Vec<String> {
    let mut text = line.trim();
    if text.starts_with('|') {
        text = &text[1..];
    }
    if let Some(rest) = text.strip_suffix('|') {
        if !ends_with_escaped_pipe(rest) {
            text = rest;
        }
    }

    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cell.push('|');
            }
            '|' => {
                cells.push(cell.trim().to_owned());
                cell.clear();
            }
            _ => cell.push(ch),
        }
    }
    cells.push(cell.trim().to_owned());
    cells
}

fn ends_with_escaped_pipe(text: &str) -> bool {
    text.chars().rev().take_while(|ch| *ch == '\\').count() % 2 == 1
}

fn parse_align(cell: &str) -> Option<TableAlign> {
    let cell = cell.trim();
    let left = cell.starts_with(':');
    let right = cell.ends_with(':');
    let inner = cell.trim_matches(':');
    if inner.is_empty() || !inner.chars().all(|ch| ch == '-') {
        return None;
    }
    Some(match (left, right) {
        (true, true) => TableAlign::Center,
        (true, false) => TableAlign::Left,
        (false, true) => TableAlign::Right,
        (false, false) => TableAlign::None,
    })
}

fn format_row(cells: &[String], columns: usize) -> String {
    let mut row = String::from("|");
    for col in 0..columns {
        row.push(' ');
        row.push_str(&escape_cell(cells.get(col).map_or("", String::as_str)));
        row.push_str(" |");
    }
    row
}

fn escape_cell(text: &str) -> String {
    text.trim()
        .replace(['\r', '\n', '\t'], " ")
        .replace('|', "\\|")
}

fn unescaped_pipes(text: &str) -> usize {
    let mut count = 0;
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '|' {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_alignment_and_escaped_pipes() {
        let source = "| Name | Value |\n| :--- | ---: |\n| a\\|b | 1 |\n| c | 2 |";
        let table = Table::parse(source).expect("table");
        assert_eq!(table.aligns, vec![TableAlign::Left, TableAlign::Right]);
        assert_eq!(table.cell_text(0, 0), "Name");
        assert_eq!(table.cell_text(1, 0), "a|b");
        assert_eq!(table.to_markdown(), source);
    }

    #[test]
    fn padding_rows_and_columns_round_trips() {
        let source = "| A | B |\n| --- | --- |\n| 1 |";
        let table = Table::parse(source).expect("table");
        assert_eq!(table.rows[0], vec!["1".to_owned(), String::new()]);
        assert_eq!(table.to_markdown(), "| A | B |\n| --- | --- |\n| 1 |  |");
    }

    #[test]
    fn inserts_and_removes_rows_and_columns() {
        let mut table = Table::parse("| A | B |\n| --- | --- |\n| 1 | 2 |").expect("table");
        let row = table.insert_row_after(1);
        assert_eq!(row, 2);
        assert_eq!(table.visual_row_count(), 3);
        let col = table.insert_column_after(0);
        assert_eq!(col, 1);
        assert_eq!(table.column_count(), 3);
        assert!(table.remove_row(2));
        assert!(table.remove_column(1));
        assert_eq!(table.to_markdown(), "| A | B |\n| --- | --- |\n| 1 | 2 |");
        assert!(!table.remove_row(0));
    }

    #[test]
    fn updates_column_alignment_in_markdown() {
        let mut table = Table::parse("| A | B |\n| --- | --- |\n| 1 | 2 |").expect("table");
        table.set_alignment(0, TableAlign::Center);
        table.set_alignment(1, TableAlign::Right);
        assert_eq!(
            table.to_markdown(),
            "| A | B |\n| :---: | ---: |\n| 1 | 2 |"
        );
    }

    #[test]
    fn maps_source_bytes_to_cells() {
        let source = "| A | B |\n| --- | --- |\n| 1 | 2 |";
        let table = Table::parse(source).expect("table");
        assert_eq!(table.cell_at_byte(source, 0), (0, 0));
        assert_eq!(
            table.cell_at_byte(source, source.find('B').unwrap()),
            (0, 1)
        );
        assert_eq!(
            table.cell_at_byte(source, source.rfind('2').unwrap()),
            (1, 1)
        );
    }

    #[test]
    fn editor_moves_between_cells_and_adds_rows() {
        let mut editor =
            TableEditor::new("| A | B |\n| --- | --- |\n| 1 | 2 |", 3).expect("editor");
        assert_eq!(editor.active, CellPos { row: 0, col: 0 });
        editor.move_next(true);
        assert_eq!(editor.active, CellPos { row: 0, col: 1 });
        editor.move_next(true);
        assert_eq!(editor.active, CellPos { row: 1, col: 0 });
        editor.move_next(true);
        assert_eq!(editor.active, CellPos { row: 1, col: 1 });
        editor.move_next(true);
        assert_eq!(editor.active, CellPos { row: 2, col: 0 });
        assert_eq!(editor.table.visual_row_count(), 3);
    }
}
