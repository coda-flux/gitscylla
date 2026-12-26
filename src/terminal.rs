#[cfg(unix)]
use std::os::unix::{io::FromRawFd, process::CommandExt};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
#[link(name = "util")]
extern "C" {}

#[cfg(unix)]
const CTRL_C: u8 = 3;

pub const DEFAULT_FG: u32 = 0xd3d6de;
pub const DEFAULT_BG: u32 = 0x14171c;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    /// Accents and joiners drawn on top of the character.
    marks: [Option<char>; 2],
    pub fg: u32,
    pub bg: Option<u32>,
    pub bold: bool,
}

/// The second column of a wide character, such as a Chinese one or an emoji.
const WIDE_END: char = '\0';

fn columns(ch: char) -> usize {
    unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1)
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            marks: [None; 2],
            fg: DEFAULT_FG,
            bg: None,
            bold: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct StyledSpan {
    pub text: String,
    pub fg: u32,
    pub bg: Option<u32>,
}

pub const CURSOR_BG: u32 = 0x48b8b1;

#[derive(Clone, Debug)]
pub struct RenderRow {
    pub spans: Vec<StyledSpan>,
}

enum ParseState {
    Normal,
    Esc,
    EscCharset,
    Csi(Vec<u8>),
    Osc(bool), // true if saw ESC waiting for '\'
}

/// What a program saves with `ESC 7` and gets back with `ESC 8`.
#[derive(Clone, Copy)]
struct SavedCursor {
    row: usize,
    col: usize,
    fg: u32,
    bg: Option<u32>,
    bold: bool,
    inverse: bool,
}

impl Default for SavedCursor {
    fn default() -> Self {
        Self { row: 0, col: 0, fg: DEFAULT_FG, bg: None, bold: false, inverse: false }
    }
}

/// Makes a grid shorter. Empty rows below the cursor go first, then rows from the top, which are returned.
fn shorten(grid: &mut Vec<Vec<Cell>>, cursor_row: usize, rows: usize) -> Vec<Vec<Cell>> {
    while grid.len() > rows.max(cursor_row + 1)
        && grid.last().is_some_and(|row| row.iter().all(|cell| *cell == Cell::default()))
    {
        grid.pop();
    }
    let extra = grid.len().saturating_sub(rows);
    grid.drain(..extra).collect()
}

pub struct TerminalScreen {
    pub rows: usize,
    pub cols: usize,
    grid: Vec<Vec<Cell>>,
    alt_grid: Option<(Vec<Vec<Cell>>, usize, usize)>,
    saved_cursor: SavedCursor,
    scrollback: Vec<Vec<Cell>>,
    scrollback_limit: usize,
    pub cursor_row: usize,
    pub cursor_col: usize,
    pub cursor_visible: bool,
    /// The program wants to know which text was pasted.
    marks_pastes: bool,
    fg: u32,
    bg: Option<u32>,
    bold: bool,
    inverse: bool,
    scroll_top: usize,
    scroll_bottom: usize,
    state: ParseState,
    utf8_buf: Vec<u8>,
}

impl TerminalScreen {
    pub fn new(rows: usize, cols: usize) -> Self {
        let rows = rows.max(4);
        let cols = cols.max(20);
        Self {
            rows,
            cols,
            grid: vec![vec![Cell::default(); cols]; rows],
            alt_grid: None,
            saved_cursor: SavedCursor::default(),
            scrollback: Vec::new(),
            scrollback_limit: 500,
            cursor_row: 0,
            cursor_col: 0,
            cursor_visible: true,
            marks_pastes: false,
            fg: DEFAULT_FG,
            bg: None,
            bold: false,
            inverse: false,
            scroll_top: 0,
            scroll_bottom: rows - 1,
            state: ParseState::Normal,
            utf8_buf: Vec::new(),
        }
    }

    pub fn clear_all(&mut self) {
        self.scrollback.clear();
        for row in &mut self.grid {
            row.fill(Cell::default());
        }
        self.cursor_row = 0;
        self.cursor_col = 0;
    }

    pub fn resize(&mut self, rows: usize, cols: usize) {
        let rows = rows.max(4);
        let cols = cols.max(20);
        if self.rows == rows && self.cols == cols {
            return;
        }
        for row in &mut self.grid {
            row.resize(cols, Cell::default());
        }
        if rows > self.rows {
            for _ in self.rows..rows {
                self.grid.push(vec![Cell::default(); cols]);
            }
        } else {
            let removed = shorten(&mut self.grid, self.cursor_row, rows);
            self.cursor_row = self.cursor_row.saturating_sub(removed.len());
            if self.alt_grid.is_none() {
                self.scrollback.extend(removed);
            }
        }
        self.rows = rows;
        self.cols = cols;
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.cursor_col = self.cursor_col.min(cols - 1);
        self.trim_scrollback();
    }

    fn trim_scrollback(&mut self) {
        let excess = self.scrollback.len().saturating_sub(self.scrollback_limit);
        self.scrollback.drain(..excess);
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.process_byte(b);
        }
    }

    fn process_byte(&mut self, b: u8) {
        match &mut self.state {
            ParseState::Normal => {
                if !self.utf8_buf.is_empty() {
                    if (b & 0xC0) == 0x80 {
                        self.utf8_buf.push(b);
                        let ch = match std::str::from_utf8(&self.utf8_buf) {
                            Ok(text) => text.chars().next(),
                            Err(error) if error.error_len().is_some() => Some(char::REPLACEMENT_CHARACTER),
                            Err(_) => None,
                        };
                        if let Some(ch) = ch {
                            self.utf8_buf.clear();
                            self.put_char(ch);
                        }
                        return;
                    }
                    self.utf8_buf.clear();
                    self.put_char(char::REPLACEMENT_CHARACTER);
                }
                match b {
                    0x1b => self.state = ParseState::Esc,
                    b'\r' => self.cursor_col = 0,
                    b'\n' | 0x0b | 0x0c => self.line_feed(),
                    0x08 => self.cursor_col = self.cursor_col.saturating_sub(1),
                    b'\t' => {
                        let next = ((self.cursor_col / 8) + 1) * 8;
                        self.cursor_col = next.min(self.cols - 1);
                    }
                    0x07 | 0x00 | 0x0e | 0x0f => {}
                    0x20..=0x7e => self.put_char(b as char),
                    0xC2..=0xF4 => self.utf8_buf.push(b),
                    0x80..=0xFF => self.put_char(char::REPLACEMENT_CHARACTER),
                    _ => {}
                }
            }
            ParseState::Esc => match b {
                b'[' => self.state = ParseState::Csi(Vec::new()),
                0x1b => {}
                // Titles, and queries that are skipped up to their end mark.
                b']' | b'P' | b'X' | b'^' | b'_' => self.state = ParseState::Osc(false),
                b' ' | b'#' | b'%' | b'(' | b')' | b'*' | b'+' | b'-' | b'.' | b'/' => self.state = ParseState::EscCharset,
                b'M' => {
                    self.reverse_index();
                    self.state = ParseState::Normal;
                }
                b'D' | b'E' => {
                    if b == b'E' {
                        self.cursor_col = 0;
                    }
                    self.line_feed();
                    self.state = ParseState::Normal;
                }
                b'7' | b'8' => {
                    if b == b'7' { self.save_cursor() } else { self.restore_cursor() }
                    self.state = ParseState::Normal;
                }
                b'c' => *self = Self::new(self.rows, self.cols),
                _ => self.state = ParseState::Normal,
            },
            ParseState::EscCharset => {
                self.state = ParseState::Normal;
            }
            ParseState::Osc(saw_esc) => {
                if b == 0x07 || (*saw_esc && b == b'\\') {
                    self.state = ParseState::Normal;
                } else {
                    *saw_esc = b == 0x1b;
                }
            }
            ParseState::Csi(_) if b == 0x1b => self.state = ParseState::Esc,
            ParseState::Csi(_) if matches!(b, 0x18 | 0x1a) => self.state = ParseState::Normal,
            ParseState::Csi(buf) => {
                if (0x40..=0x7e).contains(&b) {
                    let params = std::mem::take(buf);
                    self.state = ParseState::Normal;
                    self.dispatch_csi(&params, b);
                } else if buf.len() < 64 {
                    buf.push(b);
                }
            }
        }
    }

    fn put_char(&mut self, ch: char) {
        let width = columns(ch);
        if width == 0 {
            self.add_mark(ch);
            return;
        }
        if self.cursor_col + width > self.cols {
            self.cursor_col = 0;
            self.line_feed();
        }
        let (fg, bg) = if self.inverse {
            (self.bg.unwrap_or(DEFAULT_BG), Some(self.fg))
        } else {
            (self.fg, self.bg)
        };
        let cell = Cell { ch, marks: [None; 2], fg, bg, bold: self.bold };
        let col = self.cursor_col;
        let end = col + width;
        let row = &mut self.grid[self.cursor_row];
        // Overwriting half of a wide character clears its other half.
        if row[col].ch == WIDE_END && col > 0 {
            row[col - 1].ch = ' ';
        }
        if row.get(end).is_some_and(|next| next.ch == WIDE_END) {
            row[end].ch = ' ';
        }
        row[col] = cell;
        row[col + 1..end].fill(Cell { ch: WIDE_END, ..cell });
        self.cursor_col = end;
    }

    fn add_mark(&mut self, mark: char) {
        let row = &mut self.grid[self.cursor_row];
        let base = row[..self.cursor_col.min(self.cols)].iter_mut().rfind(|cell| cell.ch != WIDE_END);
        if let Some(free) = base.and_then(|cell| cell.marks.iter_mut().find(|slot| slot.is_none())) {
            *free = Some(mark);
        }
    }

    fn line_feed(&mut self) {
        if self.cursor_row == self.scroll_bottom {
            let removed = self.grid.remove(self.scroll_top);
            if self.alt_grid.is_none() && self.scroll_top == 0 && self.scroll_bottom == self.rows - 1 {
                self.scrollback.push(removed);
                self.trim_scrollback();
            }
            self.grid
                .insert(self.scroll_bottom, vec![Cell::default(); self.cols]);
        } else {
            self.cursor_row = (self.cursor_row + 1).min(self.rows - 1);
        }
    }

    fn reverse_index(&mut self) {
        if self.cursor_row == self.scroll_top {
            self.grid.remove(self.scroll_bottom);
            self.grid
                .insert(self.scroll_top, vec![Cell::default(); self.cols]);
        } else {
            self.cursor_row = self.cursor_row.saturating_sub(1);
        }
    }

    fn save_cursor(&mut self) {
        self.saved_cursor = SavedCursor {
            row: self.cursor_row,
            col: self.cursor_col,
            fg: self.fg,
            bg: self.bg,
            bold: self.bold,
            inverse: self.inverse,
        };
    }

    fn restore_cursor(&mut self) {
        let saved = self.saved_cursor;
        self.cursor_row = saved.row.min(self.rows - 1);
        self.cursor_col = saved.col.min(self.cols - 1);
        self.fg = saved.fg;
        self.bg = saved.bg;
        self.bold = saved.bold;
        self.inverse = saved.inverse;
    }

    fn dispatch_csi(&mut self, raw: &[u8], final_byte: u8) {
        let s = std::str::from_utf8(raw).unwrap_or("");
        let (private, body) = if let Some(rest) = s.strip_prefix('?') {
            (true, rest)
        } else if s.starts_with(['<', '=', '>']) || s.contains(|c| (' '..='/').contains(&c)) {
            // Keyboard modes, cursor shapes, and other requests that change nothing on screen.
            return;
        } else {
            (false, s)
        };
        let nums: Vec<usize> = if body.is_empty() {
            vec![]
        } else {
            body.split(';')
                .map(|p| p.parse::<usize>().unwrap_or(0))
                .collect()
        };
        let n = |idx: usize, default: usize| -> usize {
            nums.get(idx).copied().filter(|&v| v > 0).unwrap_or(default)
        };
        let raw_n = |idx: usize| -> usize { nums.get(idx).copied().unwrap_or(0) };

        if private {
            match final_byte {
                b'h' => {
                    for &code in &nums {
                        match code {
                            1049 | 1047 | 47 => {
                                if self.alt_grid.is_none() {
                                    let saved = std::mem::replace(
                                        &mut self.grid,
                                        vec![vec![Cell::default(); self.cols]; self.rows],
                                    );
                                    self.alt_grid = Some((saved, self.cursor_row, self.cursor_col));
                                    self.cursor_row = 0;
                                    self.cursor_col = 0;
                                }
                            }
                            25 => self.cursor_visible = true,
                            2004 => self.marks_pastes = true,
                            _ => {}
                        }
                    }
                }
                b'l' => {
                    for &code in &nums {
                        match code {
                            1049 | 1047 | 47 => {
                                if let Some((mut saved, r, c)) = self.alt_grid.take() {
                                    // Resync saved primary grid to current dimensions in case
                                    // the terminal was resized while in the alternate screen.
                                    for row in &mut saved {
                                        row.resize(self.cols, Cell::default());
                                    }
                                    while saved.len() < self.rows {
                                        saved.push(vec![Cell::default(); self.cols]);
                                    }
                                    let removed = shorten(&mut saved, r, self.rows);
                                    let removed_rows = removed.len();
                                    self.scrollback.extend(removed);
                                    self.trim_scrollback();
                                    self.grid = saved;
                                    self.scroll_top = 0;
                                    self.scroll_bottom = self.rows - 1;
                                    self.cursor_row = r.saturating_sub(removed_rows).min(self.rows - 1);
                                    self.cursor_col = c.min(self.cols - 1);
                                }
                            }
                            25 => self.cursor_visible = false,
                            2004 => self.marks_pastes = false,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        match final_byte {
            b'A' => self.cursor_row = self.cursor_row.saturating_sub(n(0, 1)),
            b'B' => self.cursor_row = self.cursor_row.saturating_add(n(0, 1)).min(self.rows - 1),
            b'C' => self.cursor_col = self.cursor_col.saturating_add(n(0, 1)).min(self.cols - 1),
            b'D' => self.cursor_col = self.cursor_col.saturating_sub(n(0, 1)),
            b'G' => self.cursor_col = n(0, 1).saturating_sub(1).min(self.cols - 1),
            b'd' => self.cursor_row = n(0, 1).saturating_sub(1).min(self.rows - 1),
            b'H' | b'f' => {
                self.cursor_row = n(0, 1).saturating_sub(1).min(self.rows - 1);
                self.cursor_col = n(1, 1).saturating_sub(1).min(self.cols - 1);
            }
            b'J' => match raw_n(0) {
                0 => {
                    let c = self.cursor_col.min(self.cols);
                    self.grid[self.cursor_row][c..].fill(Cell::default());
                    for r in (self.cursor_row + 1)..self.rows {
                        self.grid[r].fill(Cell::default());
                    }
                }
                1 => {
                    for r in 0..self.cursor_row {
                        self.grid[r].fill(Cell::default());
                    }
                    let c = (self.cursor_col + 1).min(self.cols);
                    self.grid[self.cursor_row][..c].fill(Cell::default());
                }
                2 => {
                    for r in &mut self.grid {
                        r.fill(Cell::default());
                    }
                }
                3 => self.scrollback.clear(),
                _ => {}
            },
            b'K' => match raw_n(0) {
                0 => {
                    let c = self.cursor_col.min(self.cols);
                    self.grid[self.cursor_row][c..].fill(Cell::default());
                }
                1 => {
                    let c = (self.cursor_col + 1).min(self.cols);
                    self.grid[self.cursor_row][..c].fill(Cell::default());
                }
                2 => self.grid[self.cursor_row].fill(Cell::default()),
                _ => {}
            },
            b'P' => {
                let count = n(0, 1).min(self.cols);
                let row = &mut self.grid[self.cursor_row];
                for _ in 0..count {
                    if self.cursor_col < row.len() {
                        row.remove(self.cursor_col);
                        row.push(Cell::default());
                    }
                }
            }
            b'@' => {
                let count = n(0, 1).min(self.cols);
                let row = &mut self.grid[self.cursor_row];
                for _ in 0..count {
                    if self.cursor_col < row.len() {
                        row.insert(self.cursor_col, Cell::default());
                        row.pop();
                    }
                }
            }
            b'X' => {
                let count = n(0, 1);
                let start = self.cursor_col.min(self.cols);
                let end = start.saturating_add(count).min(self.cols);
                self.grid[self.cursor_row][start..end].fill(Cell::default());
            }
            b'L' => {
                if self.cursor_row >= self.scroll_top && self.cursor_row <= self.scroll_bottom {
                    let count = n(0, 1).min(self.scroll_bottom + 1 - self.cursor_row);
                    for _ in 0..count {
                        self.grid.remove(self.scroll_bottom);
                        self.grid
                            .insert(self.cursor_row, vec![Cell::default(); self.cols]);
                    }
                }
            }
            b'M' => {
                if self.cursor_row >= self.scroll_top && self.cursor_row <= self.scroll_bottom {
                    let count = n(0, 1).min(self.scroll_bottom + 1 - self.cursor_row);
                    for _ in 0..count {
                        self.grid.remove(self.cursor_row);
                        self.grid
                            .insert(self.scroll_bottom, vec![Cell::default(); self.cols]);
                    }
                }
            }
            b'r' => {
                let top = n(0, 1).saturating_sub(1).min(self.rows - 1);
                let bot = n(1, self.rows).saturating_sub(1).min(self.rows - 1);
                if top < bot {
                    self.scroll_top = top;
                    self.scroll_bottom = bot;
                }
                self.cursor_row = 0;
                self.cursor_col = 0;
            }
            b'E' | b'F' => {
                let count = n(0, 1);
                self.cursor_row = if final_byte == b'E' {
                    self.cursor_row.saturating_add(count).min(self.rows - 1)
                } else {
                    self.cursor_row.saturating_sub(count)
                };
                self.cursor_col = 0;
            }
            b'S' | b'T' => {
                let (from, to) = if final_byte == b'S' {
                    (self.scroll_top, self.scroll_bottom)
                } else {
                    (self.scroll_bottom, self.scroll_top)
                };
                for _ in 0..n(0, 1).min(self.rows) {
                    self.grid.remove(from);
                    self.grid.insert(to, vec![Cell::default(); self.cols]);
                }
            }
            b's' if body.is_empty() => self.save_cursor(),
            b'u' if body.is_empty() => self.restore_cursor(),
            b'm' if body.contains(':') => self.apply_colon_sgr(body),
            b'm' => self.apply_sgr(&nums),
            _ => {}
        }
    }

    /// Styles with colon parts: `38:2::r:g:b` is a color, and `4:3` is an underline shape.
    fn apply_colon_sgr(&mut self, body: &str) {
        let number = |part: &str| part.parse().unwrap_or(0);
        let mut plain: Vec<usize> = Vec::new();
        for style in body.split(';') {
            if !style.contains(':') {
                plain.push(number(style));
                continue;
            }
            if !plain.is_empty() {
                self.apply_sgr(&std::mem::take(&mut plain));
            }
            let mut parts: Vec<usize> = style.split(':').map(number).collect();
            if matches!(parts[0], 38 | 48) {
                if parts[1] == 2 && parts.len() > 5 {
                    parts.remove(2); // The color space.
                }
                self.apply_sgr(&parts);
            }
        }
        if !plain.is_empty() {
            self.apply_sgr(&plain);
        }
    }

    fn apply_sgr(&mut self, nums: &[usize]) {
        if nums.is_empty() {
            self.reset_sgr();
            return;
        }
        let mut i = 0;
        while i < nums.len() {
            match nums[i] {
                0 => self.reset_sgr(),
                1 => self.bold = true,
                22 => self.bold = false,
                7 => self.inverse = true,
                27 => self.inverse = false,
                30..=37 => self.fg = ansi_color(nums[i] - 30, self.bold),
                39 => self.fg = DEFAULT_FG,
                40..=47 => self.bg = Some(ansi_color(nums[i] - 40, false)),
                49 => self.bg = None,
                90..=97 => self.fg = ansi_color(nums[i] - 90, true),
                100..=107 => self.bg = Some(ansi_color(nums[i] - 100, true)),
                // The underline color isn't drawn, but its numbers aren't styles.
                58 => match nums.get(i + 1) {
                    Some(5) => i += 2,
                    Some(2) => i += 4,
                    _ => {}
                },
                38 | 48 => {
                    let is_fg = nums[i] == 38;
                    if i + 2 < nums.len() && nums[i + 1] == 5 {
                        let c = xterm256(nums[i + 2]);
                        if is_fg {
                            self.fg = c;
                        } else {
                            self.bg = Some(c);
                        }
                        i += 2;
                    } else if i + 4 < nums.len() && nums[i + 1] == 2 {
                        let c = ((nums[i + 2].min(255) as u32) << 16)
                            | ((nums[i + 3].min(255) as u32) << 8)
                            | (nums[i + 4].min(255) as u32);
                        if is_fg {
                            self.fg = c;
                        } else {
                            self.bg = Some(c);
                        }
                        i += 4;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn reset_sgr(&mut self) {
        self.fg = DEFAULT_FG;
        self.bg = None;
        self.bold = false;
        self.inverse = false;
    }

    pub fn snapshot(&self, focused: bool) -> Vec<RenderRow> {
        self.render_rows(self.grid.iter(), focused)
    }

    fn render_rows<'a>(
        &self,
        rows: impl Iterator<Item = &'a Vec<Cell>>,
        focused: bool,
    ) -> Vec<RenderRow> {
        let mut out = Vec::new();
        for (r, row) in rows.enumerate() {
            let last_non_empty = row
                .iter()
                .rposition(|c| c.ch != ' ' || c.bg.is_some())
                .map(|i| i + 1)
                .unwrap_or(0);
            let cursor_here = focused && self.cursor_visible && r == self.cursor_row;
            let len = if cursor_here {
                last_non_empty.max(self.cursor_col + 1).min(self.cols)
            } else {
                last_non_empty
            };
            let mut spans: Vec<StyledSpan> = Vec::new();
            for (c, &cell) in row.iter().enumerate().take(len) {
                let at_cursor = cursor_here && c == self.cursor_col;
                let mut text = String::from(cell.ch);
                if cell.ch == WIDE_END {
                    if !at_cursor && c > 0 && columns(row[c - 1].ch) == 2 {
                        continue;
                    }
                    text = " ".into();
                }
                text.extend(cell.marks.into_iter().flatten());
                let (fg, bg) = if at_cursor {
                    (DEFAULT_BG, Some(CURSOR_BG))
                } else {
                    (cell.fg, cell.bg)
                };
                if let Some(last) = spans.last_mut() {
                    if last.fg == fg && last.bg == bg {
                        last.text.push_str(&text);
                        continue;
                    }
                }
                spans.push(StyledSpan {
                    text,
                    fg,
                    bg,
                });
            }
            out.push(RenderRow { spans });
        }
        out
    }
}

const COMMAND_COLUMNS: u16 = 120;

/// Mac apps opened from the Dock have no language setting, and without one shells garble any text
/// that is not plain English.
#[cfg(unix)]
fn missing_language(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<&'static str> {
    let is_set = |name| var(name).is_some_and(|value| !value.is_empty());
    (cfg!(target_os = "macos") && !["LC_ALL", "LC_CTYPE", "LANG"].into_iter().any(is_set)).then_some("en_US.UTF-8")
}

// Give hooks terminal output streams so tools can detect colour support.
#[cfg(unix)]
pub fn capture_command(mut cmd: Command) -> io::Result<std::process::Output> {
    use std::os::fd::{AsRawFd, OwnedFd};

    let mut master = -1;
    let mut slave = -1;
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: COMMAND_COLUMNS,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut master = unsafe { std::fs::File::from_raw_fd(master) };
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
    // Both ends must close on exec, including in concurrently spawned commands.
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    cmd.env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .stdin(Stdio::null())
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    let mut child = cmd.spawn()?;
    drop(cmd);

    let mut output = Vec::new();
    let read = master.read_to_end(&mut output);
    drop(master);
    let status = child.wait()?;
    // Some systems report the closed PTY slave as EIO instead of EOF.
    if let Err(error) = read {
        if error.raw_os_error() != Some(libc::EIO) {
            return Err(error);
        }
    }
    Ok(std::process::Output {
        status,
        stdout: output,
        stderr: Vec::new(),
    })
}

#[cfg(not(unix))]
pub fn capture_command(mut cmd: Command) -> io::Result<std::process::Output> {
    cmd.env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .stdin(Stdio::null());
    cmd.output()
}

pub fn command_output_rows(output: &str) -> Vec<RenderRow> {
    let mut terminal = TerminalScreen::new(24, COMMAND_COLUMNS.into());
    terminal.scrollback_limit = usize::MAX;
    for byte in output.bytes() {
        if byte == b'\n' {
            terminal.process_byte(b'\r');
        }
        terminal.process_byte(byte);
    }
    let mut rows = terminal.render_rows(terminal.scrollback.iter().chain(&terminal.grid), false);
    while rows.last().is_some_and(|row| row.spans.is_empty()) {
        rows.pop();
    }
    rows
}

fn ansi_color(idx: usize, bright: bool) -> u32 {
    const NORMAL: [u32; 8] = [
        0x282c34, // black
        0xe06c75, // red
        0x98c379, // green
        0xe5c07b, // yellow
        0x61afef, // blue
        0xc678dd, // magenta
        0x56b6c2, // cyan
        0xd3d6de, // white
    ];
    const BRIGHT: [u32; 8] = [
        0x5c6370, // bright black
        0xf28b92, // bright red
        0xb5e095, // bright green
        0xf5d696, // bright yellow
        0x7ec4ff, // bright blue
        0xdc96f0, // bright magenta
        0x72d4e0, // bright cyan
        0xffffff, // bright white
    ];
    if bright {
        BRIGHT[idx % 8]
    } else {
        NORMAL[idx % 8]
    }
}

fn xterm256(n: usize) -> u32 {
    if n < 8 {
        ansi_color(n, false)
    } else if n < 16 {
        ansi_color(n - 8, true)
    } else if n < 232 {
        let v = n - 16;
        let r = (v / 36) * 51;
        let g = ((v / 6) % 6) * 51;
        let b = (v % 6) * 51;
        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    } else {
        let gray = (8 + (n.min(255) - 232) * 10).min(255) as u32;
        (gray << 16) | (gray << 8) | gray
    }
}

/// The bytes a terminal sends for pasted text. Marked text waits in a shell until Enter is pressed.
/// Hidden control characters could end the mark or press keys, so they are left out.
fn pasted_bytes(text: &str, marked: bool) -> Vec<u8> {
    let text: String = text
        .replace("\r\n", "\r")
        .replace('\n', "\r")
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\r' | '\t'))
        .collect();
    if marked { format!("\x1b[200~{text}\x1b[201~") } else { text }.into_bytes()
}

impl PtyTerminal {
    pub fn paste(&self, text: &str) {
        let marked = self.screen.lock().is_ok_and(|screen| screen.marks_pastes);
        self.write_bytes(&pasted_bytes(text, marked));
    }
}

/// Text on its way to the program. Writing it can take as long as the program does not read,
/// so another thread does that and the window never waits.
#[cfg(unix)]
#[derive(Default)]
struct PendingInput {
    state: Mutex<InputState>,
    changed: Condvar,
}

#[cfg(unix)]
#[derive(Default)]
struct InputState {
    waiting: VecDeque<u8>,
    /// Since when the current part is being written.
    writing: Option<Instant>,
    closed: bool,
}

#[cfg(unix)]
impl PendingInput {
    /// Writes everything that arrives to `terminal`, until the tab is closed.
    fn write_to(&self, mut terminal: std::fs::File) {
        while let Some(part) = self.next_part() {
            if terminal.write_all(&part).is_err() {
                break;
            }
        }
        self.close();
    }

    fn next_part(&self) -> Option<Vec<u8>> {
        let mut state = self.state.lock().ok()?;
        state.writing = None;
        while state.waiting.is_empty() && !state.closed {
            state = self.changed.wait(state).ok()?;
        }
        if state.closed {
            return None;
        }
        state.writing = Some(Instant::now());
        // Small enough that Ctrl+C still fits behind it in the terminal's own buffer.
        let size = state.waiting.len().min(256);
        Some(state.waiting.drain(..size).collect())
    }

    fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            state.waiting.clear();
        }
        self.changed.notify_all();
    }
}

#[cfg(unix)]
pub struct PtyTerminal {
    pub title: String,
    master_fd: libc::c_int,
    input: Arc<PendingInput>,
    child: Child,
    screen: Arc<Mutex<TerminalScreen>>,
    dirty: Arc<AtomicBool>,
}

#[cfg(unix)]
impl PtyTerminal {
    pub fn spawn(cwd: &str, shell: &str, rows: u16, cols: u16) -> Result<Self, String> {
        let default_shell = crate::platform::default_shell();
        let shell_bin = if shell.trim().is_empty() {
            default_shell.as_str()
        } else {
            shell.trim()
        };
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        let mut ws = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut ws,
            )
        };
        if rc != 0 {
            return Err("Failed to open PTY".into());
        }
        unsafe {
            libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let dup_in = unsafe { libc::fcntl(slave, libc::F_DUPFD_CLOEXEC, 0) };
        let dup_out = unsafe { libc::fcntl(slave, libc::F_DUPFD_CLOEXEC, 0) };
        if dup_in < 0 || dup_out < 0 {
            unsafe {
                if dup_in >= 0 {
                    libc::close(dup_in);
                }
                if dup_out >= 0 {
                    libc::close(dup_out);
                }
                libc::close(slave);
                libc::close(master);
            }
            return Err("Failed to duplicate PTY slave descriptors".into());
        }
        let slave_in = unsafe { Stdio::from_raw_fd(dup_in) };
        let slave_out = unsafe { Stdio::from_raw_fd(dup_out) };
        let slave_err = unsafe { Stdio::from_raw_fd(slave) };

        let mut cmd = Command::new(shell_bin);
        cmd.arg("-i")
            .current_dir(cwd)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .envs(missing_language(|name| std::env::var_os(name)).map(|value| ("LANG", value)))
            .stdin(slave_in)
            .stdout(slave_out)
            .stderr(slave_err);

        unsafe {
            cmd.pre_exec(move || {
                libc::setsid();
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                libc::ioctl(0, libc::TIOCSCTTY as libc::c_ulong, 0);
                Ok(())
            });
        }

        let child = cmd.spawn().map_err(|e| {
            unsafe { libc::close(master) };
            format!("Failed to start {shell_bin}: {e}")
        })?;

        let screen = Arc::new(Mutex::new(TerminalScreen::new(rows as usize, cols as usize)));
        let dirty = Arc::new(AtomicBool::new(true));
        let screen_bg = screen.clone();
        let dirty_bg = dirty.clone();
        let read_fd = unsafe { libc::fcntl(master, libc::F_DUPFD_CLOEXEC, 0) };
        if read_fd >= 0 {
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    let n = unsafe {
                        libc::read(read_fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
                    };
                    if n <= 0 {
                        break;
                    }
                    if let Ok(mut scr) = screen_bg.lock() {
                        scr.feed(&buf[..n as usize]);
                    }
                    dirty_bg.store(true, Ordering::Relaxed);
                }
                unsafe { libc::close(read_fd) };
            });
        }

        let input = Arc::new(PendingInput::default());
        let write_fd = unsafe { libc::fcntl(master, libc::F_DUPFD_CLOEXEC, 0) };
        if write_fd >= 0 {
            let terminal = unsafe { std::fs::File::from_raw_fd(write_fd) };
            let pending = input.clone();
            thread::spawn(move || pending.write_to(terminal));
        } else {
            input.close();
        }

        let title = std::path::Path::new(shell_bin)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("sh")
            .to_string();

        Ok(Self {
            title,
            master_fd: master,
            input,
            child,
            screen,
            dirty,
        })
    }

    pub fn write_bytes(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let Ok(mut state) = self.input.state.lock() else { return };
        if state.closed {
            return;
        }
        // Keys pressed just before Ctrl+C are only waiting for the other thread.
        let stuck = state.waiting.len() > 4096 || state.writing.is_some_and(|since| since.elapsed() > Duration::from_millis(200));
        if data == [CTRL_C] && stuck {
            // The program is not reading, and has to be stopped before the rest of a paste reaches it.
            state.waiting.clear();
            unsafe { libc::tcflush(self.master_fd, libc::TCIOFLUSH) };
        }
        state.waiting.extend(data);
        drop(state);
        self.input.changed.notify_all();
    }

    pub fn clear(&self) {
        if let Ok(mut scr) = self.screen.lock() {
            scr.clear_all();
        }
        self.write_bytes(b"\x0c");
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let rows = rows.max(4);
        let cols = cols.max(20);
        let ws = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(self.master_fd, libc::TIOCSWINSZ as libc::c_ulong, &ws);
        }
        if let Ok(mut scr) = self.screen.lock() {
            scr.resize(rows as usize, cols as usize);
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::Relaxed)
    }

    pub fn snapshot(&self, focused: bool) -> Vec<RenderRow> {
        self.screen
            .lock()
            .map(|s| s.snapshot(focused))
            .unwrap_or_default()
    }
}

#[cfg(unix)]
impl Drop for PtyTerminal {
    fn drop(&mut self) {
        self.input.close();
        let pid = self.child.id() as libc::pid_t;
        if pid > 0 {
            unsafe {
                libc::kill(-pid, libc::SIGHUP);
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        unsafe {
            libc::close(self.master_fd);
        }
    }
}

#[cfg(not(unix))]
pub struct PtyTerminal {
    pub title: String,
    stdin: Arc<Mutex<std::process::ChildStdin>>,
    child: Child,
    screen: Arc<Mutex<TerminalScreen>>,
    dirty: Arc<AtomicBool>,
}

#[cfg(not(unix))]
impl PtyTerminal {
    pub fn spawn(cwd: &str, shell: &str, rows: u16, cols: u16) -> Result<Self, String> {
        let default_shell = crate::platform::default_shell();
        let shell_bin = if shell.trim().is_empty() {
            default_shell.as_str()
        } else {
            shell.trim()
        };
        let mut cmd = Command::new(shell_bin);
        cmd.current_dir(cwd)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start {shell_bin}: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| format!("Failed to open stdin for {shell_bin}"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let screen = Arc::new(Mutex::new(TerminalScreen::new(rows as usize, cols as usize)));
        let dirty = Arc::new(AtomicBool::new(true));

        let spawn_reader = |mut reader: Box<dyn Read + Send>,
                            scr: Arc<Mutex<TerminalScreen>>,
                            flg: Arc<AtomicBool>| {
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut s) = scr.lock() {
                                for &b in &buf[..n] {
                                    if b == b'\n' {
                                        s.process_byte(b'\r');
                                    }
                                    s.process_byte(b);
                                }
                            }
                            flg.store(true, Ordering::Relaxed);
                        }
                    }
                }
            });
        };
        if let Some(out) = stdout {
            spawn_reader(Box::new(out), screen.clone(), dirty.clone());
        }
        if let Some(err) = stderr {
            spawn_reader(Box::new(err), screen.clone(), dirty.clone());
        }

        let title = std::path::Path::new(shell_bin)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("shell")
            .to_string();

        Ok(Self {
            title,
            stdin: Arc::new(Mutex::new(stdin)),
            child,
            screen,
            dirty,
        })
    }

    pub fn write_bytes(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let normalized: Vec<u8> = data
            .iter()
            .map(|&b| if b == b'\r' { b'\n' } else { b })
            .collect();
        if let Ok(mut input) = self.stdin.lock() {
            let _ = input.write_all(&normalized);
            let _ = input.flush();
        }
        if let Ok(mut scr) = self.screen.lock() {
            for &b in data {
                if b == b'\r' {
                    scr.feed(b"\r\n");
                } else if b >= 0x20 && b < 0x7f {
                    scr.process_byte(b);
                }
            }
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn clear(&self) {
        if let Ok(mut scr) = self.screen.lock() {
            scr.clear_all();
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let rows = rows.max(4);
        let cols = cols.max(20);
        if let Ok(mut scr) = self.screen.lock() {
            scr.resize(rows as usize, cols as usize);
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::Relaxed)
    }

    pub fn snapshot(&self, focused: bool) -> Vec<RenderRow> {
        self.screen
            .lock()
            .map(|s| s.snapshot(focused))
            .unwrap_or_default()
    }
}

#[cfg(not(unix))]
impl Drop for PtyTerminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ansi_colors_and_cursor_movement() {
        let mut scr = TerminalScreen::new(6, 40);
        scr.feed(b"\x1b[32mhello\x1b[0m world\r\nline2");
        let rows = scr.snapshot(false);
        assert_eq!(rows[0].spans.len(), 2);
        assert_eq!(rows[0].spans[0].text, "hello");
        assert_eq!(rows[0].spans[0].fg, ansi_color(2, false));
        assert_eq!(rows[0].spans[1].text, " world");
        assert_eq!(rows[1].spans[0].text, "line2");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn shells_get_a_language_only_when_none_is_set() {
        let given = |name: &'static str, value: &'static str| {
            missing_language(move |asked| (asked == name).then(|| value.into()))
        };
        assert_eq!(given("HOME", "/"), Some("en_US.UTF-8"));
        assert_eq!(given("LANG", ""), Some("en_US.UTF-8"));
        for name in ["LC_ALL", "LC_CTYPE", "LANG"] {
            assert_eq!(given(name, "de_DE.UTF-8"), None, "{name}");
        }
    }

    #[test]
    fn wide_characters_take_two_columns_and_accents_none() {
        let line = |scr: &TerminalScreen, row: usize| -> String {
            scr.snapshot(false)[row].spans.iter().map(|span| span.text.as_str()).collect()
        };
        let mut scr = TerminalScreen::new(4, 20);
        scr.feed("ab漢🎉".as_bytes());
        assert_eq!((line(&scr, 0).as_str(), scr.cursor_col), ("ab漢🎉", 6));
        // How a shell deletes the last two characters.
        scr.feed(b"\x08\x08  \x08\x08\x08\x08  \x08\x08");
        assert_eq!((line(&scr, 0).trim_end(), scr.cursor_col), ("ab", 2));

        // Accents sent separately, as in Mac file names, and joined emoji.
        scr.feed("\r\x1b[Ke\u{302}\u{301}x👩\u{200d}💻!".as_bytes());
        assert_eq!((line(&scr, 0).as_str(), scr.cursor_col), ("e\u{302}\u{301}x👩\u{200d}💻!", 7));
        // A wide character that does not fit moves to the next line whole.
        scr.feed("\x1b[1;20H漢".as_bytes());
        assert_eq!((line(&scr, 1).as_str(), scr.cursor_row, scr.cursor_col), ("漢", 1, 2));

        // Writing over either half clears the other.
        scr.feed("\r漢漢\x1b[1;1H\x1b[2;2Hx\x1b[2;3Hy".as_bytes());
        assert_eq!(line(&scr, 1), " xy");
        // The cursor covers a wide character once.
        scr.feed("\r\x1b[K漢z\r".as_bytes());
        let spans = scr.snapshot(true)[1].spans.clone();
        assert_eq!(spans.iter().map(|s| (s.text.as_str(), s.bg)).collect::<Vec<_>>(), [("漢", Some(CURSOR_BG)), ("z", None)]);
        // Nothing to put an accent on.
        scr.feed("\r\u{301}".as_bytes());
        assert_eq!(line(&scr, 1), "漢z");
    }

    #[test]
    fn live_pty_runs_interactive_command() {
        let pty = PtyTerminal::spawn("/tmp", "/bin/sh", 12, 80).unwrap();
        pty.write_bytes(b"echo pty-live-ok\r");
        let mut found = false;
        for _ in 0..40 {
            thread::sleep(std::time::Duration::from_millis(50));
            let rows = pty.snapshot(false);
            if rows.iter().any(|r| {
                r.spans
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>()
                    .contains("pty-live-ok")
            }) {
                found = true;
                break;
            }
        }
        assert!(found, "PTY output should contain pty-live-ok");
    }

    #[test]
    fn pasted_text_is_marked_when_the_program_asks() {
        let mut screen = TerminalScreen::new(4, 20);
        assert!(!screen.marks_pastes);
        screen.feed(b"\x1b[?2004h");
        assert!(screen.marks_pastes);
        screen.feed(b"\x1b[?2004l");
        assert!(!screen.marks_pastes);
        screen.feed(b"\x1b[?2004h\x1bc");
        assert!(!screen.marks_pastes, "a reset ends it");

        assert_eq!(pasted_bytes("a\r\nb\n\tc", false), b"a\rb\r\tc");
        assert_eq!(pasted_bytes("é\n", true), "\x1b[200~é\r\x1b[201~".as_bytes());
        // Text from a web page must not end the mark and then press Enter.
        assert_eq!(pasted_bytes("ls\x1b[201~\nrm\x03\u{9b}x", true), b"\x1b[200~ls[201~\rrmx\x1b[201~");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pasted_lines_wait_for_enter() {
        let dir = tempfile::tempdir().unwrap();
        let pty = PtyTerminal::spawn(dir.path().to_str().unwrap(), "/bin/sh", 12, 80).unwrap();
        // Never reads the zsh settings of whoever runs the test.
        pty.write_bytes(b"exec /bin/zsh -f\r");
        pty.write_bytes(b"PS1='ready '; touch started\r");
        wait_until("zsh starts", || dir.path().join("started").exists());
        wait_until("zsh asks for marks", || pty.screen.lock().unwrap().marks_pastes);
        pty.paste("touch one\ntouch two\n");
        thread::sleep(Duration::from_millis(700));
        assert!(!dir.path().join("one").exists(), "nothing runs by itself");
        pty.write_bytes(b"\r");
        wait_until("both lines run", || dir.path().join("one").exists() && dir.path().join("two").exists());
    }

    #[cfg(unix)]
    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    fn shows(pty: &PtyTerminal, text: &str) -> bool {
        let line = |row: &RenderRow| row.spans.iter().map(|span| span.text.as_str()).collect::<String>();
        pty.snapshot(false).iter().any(|row| line(row).trim_end() == text)
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_does_not_read_never_blocks_the_window() {
        let pty = PtyTerminal::spawn("/tmp", "/bin/sh", 12, 80).unwrap();
        pty.write_bytes(b"echo started; sleep 60\r");
        wait_until("the command starts", || shows(&pty, "started"));
        let start = Instant::now();
        pty.write_bytes("echo pasted\r".repeat(5_000).as_bytes());
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
        thread::sleep(Duration::from_millis(300));
        assert!(pty.input.state.lock().unwrap().writing.is_some(), "the paste is stuck");

        pty.write_bytes(&[CTRL_C]);
        pty.write_bytes(b"\recho stopped\r");
        wait_until("Ctrl+C gets through", || shows(&pty, "stopped"));

        // Closing the tab in the same state ends the thread too.
        pty.write_bytes(b"echo again; sleep 60\r");
        wait_until("the second command starts", || shows(&pty, "again"));
        pty.write_bytes("echo pasted\r".repeat(5_000).as_bytes());
        thread::sleep(Duration::from_millis(300));
        let input = Arc::downgrade(&pty.input);
        drop(pty);
        wait_until("the writing thread ends", || input.strong_count() == 0);
    }

    #[cfg(unix)]
    #[test]
    fn ctrl_c_only_drops_input_that_is_stuck() {
        // Nothing is written to a terminal here, so everything stays in the queue.
        let mut pty = PtyTerminal::spawn("/tmp", "/bin/sh", 12, 80).unwrap();
        pty.input = Default::default();
        let waiting = |pty: &PtyTerminal| pty.input.state.lock().unwrap().waiting.iter().copied().collect::<Vec<u8>>();
        pty.write_bytes(b"abc");
        pty.write_bytes(&[CTRL_C]);
        assert_eq!(waiting(&pty), b"abc\x03");
        pty.input.state.lock().unwrap().writing = Some(Instant::now() - Duration::from_secs(1));
        pty.write_bytes(b"d");
        assert_eq!(waiting(&pty), b"abc\x03d");
        pty.write_bytes(&[CTRL_C]);
        assert_eq!(waiting(&pty), [CTRL_C]);
        pty.input.state.lock().unwrap().writing = None;
        pty.write_bytes(&[b'x'; 5_000]);
        pty.write_bytes(&[CTRL_C]);
        assert_eq!(waiting(&pty), [CTRL_C]);
    }

    #[cfg(unix)]
    #[test]
    fn a_long_paste_arrives_whole_and_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let pty = PtyTerminal::spawn(dir.path().to_str().unwrap(), "/bin/sh", 12, 80).unwrap();
        pty.write_bytes(b"echo ready; cat > pasted\r");
        wait_until("cat starts", || shows(&pty, "ready"));
        let text: String = (0..3_000).map(|n| format!("line {n} é\n")).collect();
        for part in text.replace('\n', "\r").as_bytes().chunks(7_001) {
            pty.write_bytes(part);
        }
        pty.write_bytes(&[4]);
        let file = dir.path().join("pasted");
        wait_until("everything arrives", || std::fs::read(&file).is_ok_and(|bytes| bytes.len() >= text.len()));
        assert!(std::fs::read_to_string(file).unwrap() == text);

        // A tab that waits for keys leaves no thread behind either.
        let input = Arc::downgrade(&pty.input);
        drop(pty);
        wait_until("the writing thread ends", || input.strong_count() == 0);
    }

    #[test]
    fn terminal_handles_scrollback_resize_and_clear_screen() {
        let mut scr = TerminalScreen::new(4, 20);
        scr.feed(b"row1\r\nrow2\r\nrow3\r\nrow4\r\nrow5\r\nrow6");
        assert_eq!(scr.scrollback.len(), 2, "scrollback should retain scrolled-off rows");
        let sb0: String = scr.scrollback[0].iter().take(4).map(|c| c.ch).collect();
        assert_eq!(sb0, "row1");
        let rows = scr.snapshot(false);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].spans[0].text, "row3");
        assert_eq!(rows[3].spans[0].text, "row6");

        scr.resize(6, 30);
        assert_eq!(scr.rows, 6);
        assert_eq!(scr.cols, 30);
        scr.feed(b"\x1b[2J\x1b[Hcleared");
        let after = scr.snapshot(false);
        assert_eq!(after.len(), 6);
        assert_eq!(after[0].spans[0].text, "cleared");

        scr.clear_all();
        assert!(scr.scrollback.is_empty());
        assert!(scr.snapshot(false).iter().all(|r| r.spans.is_empty()));
    }

    #[test]
    fn terminal_alt_screen_preserves_primary_grid_and_cursor() {
        let mut scr = TerminalScreen::new(4, 20);
        scr.feed(b"primary-line\r\nsecond");
        let saved_row = scr.cursor_row;
        let saved_col = scr.cursor_col;

        // Enter alternate screen, draw content, exit back to primary
        scr.feed(b"\x1b[?1049hALT-SCREEN\r\nrow2\r\nrow3\r\nrow4\r\nrow5");
        let alt_rows = scr.snapshot(false);
        assert!(alt_rows
            .iter()
            .any(|r| r.spans.iter().any(|s| s.text.contains("row5"))));
        assert!(scr.scrollback.is_empty(), "alt screen should not push into primary scrollback");

        scr.feed(b"\x1b[?1049l");
        assert_eq!(scr.cursor_row, saved_row);
        assert_eq!(scr.cursor_col, saved_col);
        let restored = scr.snapshot(false);
        assert_eq!(restored[0].spans[0].text, "primary-line");
        assert_eq!(restored[1].spans[0].text, "second");
    }

    #[test]
    fn terminal_handles_256_color_rgb_inverse_and_reset() {
        let mut scr = TerminalScreen::new(4, 40);
        scr.feed(b"\x1b[38;5;196mR\x1b[38;2;10;20;30m\x1b[48;2;40;50;60mT\x1b[7mI\x1b[0mN");
        let rows = scr.snapshot(false);
        let spans = &rows[0].spans;
        assert_eq!(spans.len(), 4);
        assert_eq!(spans[0].text, "R");
        assert_eq!(spans[0].fg, xterm256(196));
        assert_eq!(spans[1].text, "T");
        assert_eq!(spans[1].fg, 0x0a141e);
        assert_eq!(spans[1].bg, Some(0x28323c));
        // Inverse swaps fg and bg
        assert_eq!(spans[2].text, "I");
        assert_eq!(spans[2].fg, 0x28323c);
        assert_eq!(spans[2].bg, Some(0x0a141e));
        // Reset restores defaults
        assert_eq!(spans[3].text, "N");
        assert_eq!(spans[3].fg, DEFAULT_FG);
        assert_eq!(spans[3].bg, None);
    }

    #[test]
    fn terminal_handles_split_utf8_cursor_visibility_and_scrollback_cap() {
        let mut scr = TerminalScreen::new(4, 20);
        // Feed multi-byte UTF-8 one byte at a time
        for &b in "café 🚀 漢".as_bytes() {
            scr.feed(&[b]);
        }
        let rows = scr.snapshot(false);
        assert_eq!(rows[0].spans[0].text, "café 🚀 漢");

        // Cursor visibility toggle
        scr.feed(b"\x1b[?25l");
        assert!(!scr.cursor_visible);
        scr.feed(b"\x1b[?25h");
        assert!(scr.cursor_visible);

        // Scrollback cap (500)
        for i in 0..550 {
            scr.feed(format!("\r\nline-{i}").as_bytes());
        }
        assert_eq!(scr.scrollback.len(), 500);
    }

    #[test]
    fn terminal_handles_erase_in_line_modes_and_cursor_movement() {
        let mut scr = TerminalScreen::new(4, 20);
        scr.feed(b"abcdefghij");
        // Move cursor left 5 (to col 5) and erase to EOL (\x1b[0K)
        scr.feed(b"\x1b[5D\x1b[0K");
        assert_eq!(scr.snapshot(false)[0].spans[0].text, "abcde");

        // Move to col 3 (1-based \x1b[3G) and erase to BOL (\x1b[1K)
        scr.feed(b"\x1b[3G\x1b[1K");
        assert_eq!(scr.snapshot(false)[0].spans[0].text, "   de");

        // Erase entire line (\x1b[2K)
        scr.feed(b"\x1b[2K");
        assert!(scr.snapshot(false)[0].spans.is_empty());

        // Cursor movement clamps within grid bounds
        scr.feed(b"\x1b[99A\x1b[99D");
        assert_eq!((scr.cursor_row, scr.cursor_col), (0, 0));
        scr.feed(b"\x1b[99B\x1b[99C");
        assert_eq!((scr.cursor_row, scr.cursor_col), (3, 19));
    }

    #[test]
    fn terminal_handles_scroll_region_without_corrupting_margins() {
        let mut scr = TerminalScreen::new(4, 20);
        scr.feed(b"HEADER\r\nmid1\r\nmid2\r\nFOOTER");
        // Restrict scroll region to rows 2..=3 (1-based), move to row 3 col 1, feed newline + mid3
        scr.feed(b"\x1b[2;3r\x1b[3;1H\r\nmid3");
        let rows = scr.snapshot(false);
        assert_eq!(rows[0].spans[0].text, "HEADER");
        assert_eq!(rows[1].spans[0].text, "mid2");
        assert_eq!(rows[2].spans[0].text, "mid3");
        assert_eq!(rows[3].spans[0].text, "FOOTER");

        scr.feed(b"\x1b[4;1H\n\x1b[1;1H\x1bM");
        assert_eq!(scr.cursor_row, 0);
        for (row, expected) in scr.grid.iter().zip(["HEADER", "mid2", "mid3", "FOOTER"]) {
            let text: String = row.iter().map(|cell| cell.ch).collect();
            assert_eq!(text.trim_end(), expected);
        }
    }

    #[test]
    fn terminal_keeps_partial_scrolls_out_of_history() {
        let mut screen = TerminalScreen::new(4, 20);
        screen.feed(b"first\r\nsecond\r\nthird\r\nfooter");
        screen.feed(b"\x1b[1;3r\x1b[3;1H\r\nfourth");
        assert!(screen.scrollback.is_empty());
        assert_eq!(screen.snapshot(false)[3].spans[0].text, "footer");
    }

    #[test]
    fn terminal_recovers_from_invalid_utf8_and_ignores_secondary_controls() {
        let mut screen = TerminalScreen::new(4, 20);
        screen.feed(b"A\xf0");
        screen.feed(b"B\xffC");
        screen.feed(b"\x1b[>25lD");
        assert!(screen.cursor_visible);
        assert_eq!(screen.snapshot(false)[0].spans[0].text, "A�B�CD");
    }

    #[test]
    fn terminal_preserves_visible_text_when_clearing_history() {
        let mut scr = TerminalScreen::new(12, 20);
        scr.scrollback_limit = 3;
        scr.feed(b"\x1b[10;1Hvisible");
        scr.resize(4, 20);
        assert_eq!(scr.scrollback.len(), 3);
        scr.feed(b"\x1b[3J");
        assert!(scr.scrollback.is_empty());
        assert_eq!(scr.grid[3][0].ch, 'v');
    }

    #[test]
    fn terminal_restores_cursor_with_its_row_after_alternate_screen_shrinks() {
        let mut scr = TerminalScreen::new(8, 20);
        scr.feed(b"\x1b[6;1Hprimary\x1b[?1049h");
        scr.resize(4, 20);
        scr.feed(b"\x1b[?1049l!");
        assert_eq!(scr.cursor_row, 3);
        assert_eq!((scr.grid[3][6].ch, scr.grid[3][7].ch), ('y', '!'));
    }

    #[test]
    fn terminal_survives_alt_screen_resize_and_out_of_region_insert_delete_lines() {
        // Resize while inside alternate screen, then exit and write at new bottom-right corner
        let mut scr = TerminalScreen::new(4, 20);
        scr.feed(b"primary");
        scr.feed(b"\x1b[?1049h");
        scr.resize(10, 40);
        scr.feed(b"\x1b[?1049l");
        assert_eq!(scr.grid.len(), 10);
        assert_eq!(scr.grid[0].len(), 40);
        scr.feed(b"\x1b[10;35Hbottom");
        let rows = scr.snapshot(false);
        assert_eq!(rows.len(), 10);
        assert!(rows[9].spans.iter().any(|s| s.text.contains("bottom")));

        // CSI L / M when cursor is below scroll_bottom must not panic with underflow
        scr.feed(b"\x1b[2;3r\x1b[8;1H\x1b[5L\x1b[5M");
        // Huge CSI counts and CSI X at EOL must not overflow or hang
        scr.feed(b"\x1b[1;40H@\x1b[999999999X\x1b[999999999P\x1b[999999999@\x1b[999999999B\x1b[999999999C");
        assert_eq!(scr.cursor_row, 9);
        assert_eq!(scr.cursor_col, 39);
    }

    fn lines(screen: &TerminalScreen) -> Vec<String> {
        let rows = screen.snapshot(false);
        rows.iter().map(|row| row.spans.iter().map(|span| span.text.as_str()).collect()).collect()
    }

    #[test]
    fn terminal_survives_random_output_and_resizes() {
        use crate::git::patch_tests::Random;
        const PIECES: [&[u8]; 30] = [
            b"\x1b[", b"\x1b[?", b"\x1b]0;t\x07", b"\x1b", b"M", b"c", b"\r", b"\n", b"\t", b"\x08", b"text", "é🎉".as_bytes(),
            b"\xf0\x9f", b"\xff", b"1049h", b"1049l", b"25l", b";", b"0", b"3", b"99999999999999999999", b"r", b"H", b"L",
            b"P", b"@", b"J", b"K", b"m", b"48;5;",
        ];
        let mut random = Random(8);
        for _ in 0..300 {
            let mut screen = TerminalScreen::new(6, 24);
            for _ in 0..120 {
                if random.below(15) == 0 {
                    screen.resize(random.below(14), random.below(60));
                }
                screen.feed(PIECES[random.below(PIECES.len())]);
                assert!(screen.grid.len() == screen.rows && screen.grid.iter().all(|row| row.len() == screen.cols));
                assert!(screen.cursor_row < screen.rows && screen.cursor_col <= screen.cols);
                assert!(screen.scroll_top < screen.scroll_bottom && screen.scroll_bottom < screen.rows);
                screen.snapshot(true);
            }
        }
    }

    #[test]
    fn a_smaller_panel_keeps_the_prompt_in_view() {
        for alternate in [false, true] {
            let mut screen = TerminalScreen::new(10, 20);
            screen.feed(b"hello\r\n$ ");
            if alternate {
                screen.feed(b"\x1b[?1049h");
            }
            screen.resize(5, 20);
            if alternate {
                screen.feed(b"\x1b[?1049l");
            }
            screen.feed(b"ls");
            assert_eq!(lines(&screen)[..2], ["hello", "$ ls"], "alternate {alternate}");
            assert!(screen.scrollback.is_empty(), "nothing had to scroll away");
        }
    }

    #[test]
    fn a_smaller_panel_keeps_an_empty_line_with_the_cursor() {
        let mut screen = TerminalScreen::new(10, 20);
        screen.feed(b"1\r\n2\r\n3\r\n4\r\n5\r\n");
        screen.resize(4, 20);
        screen.feed(b"6");
        assert_eq!(lines(&screen), ["3", "4", "5", "6"]);
        assert_eq!(screen.scrollback.len(), 2);
    }

    #[test]
    fn queries_from_programs_are_not_printed() {
        let mut screen = TerminalScreen::new(4, 20);
        screen.feed(b"a\x1bP+q544e;436f\x1b\\b\x1b_Gi=31\x1b\\c\x1b^x\x1b\\d");
        assert_eq!(lines(&screen)[0], "abcd");
    }

    #[test]
    fn unknown_styles_leave_the_colors_alone() {
        let mut screen = TerminalScreen::new(4, 20);
        screen.feed(b"\x1b[31m\x1b[4:3mred\x1b[58:2::1:2:3m still");
        let spans = &screen.snapshot(false)[0].spans;
        assert_eq!((spans.len(), spans[0].fg), (1, ansi_color(1, false)));
        screen.feed(b"\x1b[;m plain");
        assert_eq!(screen.snapshot(false)[0].spans[1].fg, DEFAULT_FG);
    }

    #[test]
    fn colon_colors_match_the_usual_ones() {
        let mut screen = TerminalScreen::new(4, 40);
        screen.feed(b"\x1b[38:2::1:2:3mA\x1b[38:2:1:2:3mB\x1b[38;2;1;2;3mC\x1b[58;2;0;1;7mD\x1b[1;38:5:9;48;5;12mE\x1b[38;5;9mF");
        let spans = &screen.snapshot(false)[0].spans;
        assert_eq!((spans[0].text.as_str(), spans[0].fg, spans[0].bg), ("ABCD", 0x010203, None));
        assert_eq!((spans[1].text.as_str(), spans[1].fg, spans[1].bg), ("EF", xterm256(9), Some(xterm256(12))));
    }

    #[test]
    fn programs_can_save_the_cursor_and_scroll() {
        for (save, restore) in [("\x1b7", "\x1b8"), ("\x1b[s", "\x1b[u")] {
            let mut screen = TerminalScreen::new(4, 20);
            screen.feed(format!("ab\x1b[31m{save}\x1b[0m\x1b[3;5Hx{restore}c").as_bytes());
            assert_eq!(lines(&screen)[..3], ["abc", "", "    x"], "{save:?}");
            assert_eq!(screen.snapshot(false)[0].spans[1].fg, ansi_color(1, false));
        }
        let mut screen = TerminalScreen::new(4, 20);
        screen.feed(b"1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[S");
        assert_eq!(lines(&screen), ["1", "3", "", "4"]);
        screen.feed(b"\x1b[T\x1b[4;9H\x1b[2Fup\x1b[Edown");
        assert_eq!(lines(&screen), ["1", "up", "down", "4"]);
    }

    #[test]
    fn a_reset_and_interrupted_sequences_leave_nothing_behind() {
        let mut screen = TerminalScreen::new(4, 20);
        screen.feed(b"old\x1b[?1049h\x1b[?25l\x1b[2;3r\x1b[7;31mx\x1bcnew");
        assert_eq!(lines(&screen), ["new", "", "", ""]);
        assert_eq!(screen.snapshot(false)[0].spans[0].fg, DEFAULT_FG);
        assert!(screen.cursor_visible && screen.alt_grid.is_none() && screen.scroll_bottom == 3);
        screen.feed(b"\x1b[3\x1b[31mred\x1b[3\x18!\x1b%G\x1b[<u\x1b[>1u\x1b[=1u\x1b[2 q\x1b[1 @");
        assert_eq!(lines(&screen)[0], "newred!");
        screen.feed(b"\x1b[32m\x1b[>4;1m\x1b[1G\x1b[1 @N");
        assert_eq!(lines(&screen)[0], "Newred!");
        assert_eq!(screen.snapshot(false)[0].spans[0].fg, ansi_color(2, false), "a keyboard mode is not a style");
    }
}
