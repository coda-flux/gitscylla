//! Text for the code editor. Only the lines on screen are laid out, so a file with tens of thousands
//! of lines is as quick to edit as a short one. A very long line is laid out in pieces, for the same reason.

use super::*;
use gpui::{
    AvailableSpace, Bounds, Element, GlobalElementId, HighlightStyle, InspectorElementId, LayoutId, Point,
    ShapedLine, SharedString, Style, TextLayout, TextStyle,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

/// Where the text of a field was last painted.
#[derive(Clone)]
pub(crate) enum FieldLayout {
    Plain(TextLayout),
    Code(CodeLayout),
}

impl FieldLayout {
    pub(crate) fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Plain(layout) => layout.bounds(),
            Self::Code(layout) => layout.0.borrow().as_ref().map(|painted| painted.bounds).unwrap_or_default(),
        }
    }

    pub(crate) fn line_height(&self) -> Pixels {
        match self {
            Self::Plain(layout) => layout.line_height(),
            Self::Code(layout) => layout.0.borrow().as_ref().map(|painted| painted.line_height).unwrap_or_default(),
        }
    }

    pub(crate) fn position_for_index(&self, index: usize) -> Option<Point<Pixels>> {
        match self {
            Self::Plain(layout) => layout.position_for_index(index),
            Self::Code(layout) => layout.0.borrow().as_ref()?.position_for_index(index),
        }
    }

    pub(crate) fn index_for_position(&self, position: Point<Pixels>) -> usize {
        match self {
            Self::Plain(layout) => layout.index_for_position(position).unwrap_or_else(|nearest| nearest),
            Self::Code(layout) => layout.0.borrow().as_ref().map_or(0, |painted| painted.index_for_position(position)),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct CodeLayout(Rc<RefCell<Option<Painted>>>);

struct Painted {
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    len: usize,
    /// The offset at which each line starts.
    starts: Vec<usize>,
    /// The lines that were laid out, in order: those on screen, and those around the cursor.
    lines: Vec<(usize, Line)>,
}

/// How many bytes of a long line are laid out together.
const PIECE: usize = 2048;

/// Part of a line. Most lines have only one.
struct Piece {
    start: usize,
    len: usize,
    x: Pixels,
    width: Pixels,
    /// Missing off screen, where every character is known to be equally wide.
    shape: Option<ShapedLine>,
}

struct Line(Vec<Piece>);

impl Line {
    fn width(&self) -> Pixels {
        self.0.last().map_or(px(0.), |piece| piece.x + piece.width)
    }

    fn x_for_index(&self, index: usize) -> Pixels {
        let at = self.0.partition_point(|piece| piece.start <= index).saturating_sub(1);
        let Some(piece) = self.0.get(at) else { return px(0.) };
        let within = (index - piece.start).min(piece.len);
        piece.x
            + match &piece.shape {
                Some(shape) => shape.x_for_index(within),
                None => piece.width * (within as f32 / piece.len as f32),
            }
    }

    fn index_for_x(&self, x: Pixels) -> usize {
        if x < px(0.) {
            return 0;
        }
        let at = self.0.partition_point(|piece| piece.x <= x).saturating_sub(1);
        let Some(piece) = self.0.get(at) else { return 0 };
        let within = x - piece.x;
        piece.start
            + match &piece.shape {
                Some(shape) => shape.index_for_x(within).unwrap_or(piece.len),
                None => ((within / piece.width * piece.len as f32) as usize).min(piece.len),
            }
    }
}

/// Where a piece of a long line ends. Characters that are drawn together stay together if possible.
fn piece_end(line: &str, start: usize) -> usize {
    let end = line.floor_char_boundary(start + PIECE);
    let bytes = line.as_bytes();
    let plain = |at: &usize| *at >= line.len() || bytes[*at - 1].is_ascii() && bytes[*at].is_ascii();
    (end..end + 256).find(plain).unwrap_or(end).min(line.len())
}

impl Painted {
    fn line(&self, number: usize) -> Option<&Line> {
        let at = self.lines.binary_search_by_key(&number, |(number, _)| *number).ok()?;
        Some(&self.lines[at].1)
    }

    fn top(&self, number: usize) -> Pixels {
        self.bounds.top() + self.line_height * number as f32
    }

    /// Nothing for a line that was not laid out.
    fn position_for_index(&self, index: usize) -> Option<Point<Pixels>> {
        let number = line_at(&self.starts, index);
        let x = self.line(number)?.x_for_index(index - self.starts[number]);
        Some(gpui::point(self.bounds.left() + x, self.top(number)))
    }

    fn index_for_position(&self, position: Point<Pixels>) -> usize {
        if position.y < self.bounds.top() {
            return 0;
        }
        let number = ((position.y - self.bounds.top()) / self.line_height) as usize;
        let Some(&start) = self.starts.get(number) else {
            return self.len;
        };
        let x = position.x - self.bounds.left();
        start + self.line(number).map_or(0, |line| line.index_for_x(x))
    }
}

fn line_at(starts: &[usize], index: usize) -> usize {
    starts.partition_point(|&start| start <= index).saturating_sub(1)
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect()
}

fn line_range(starts: &[usize], len: usize, number: usize) -> Range<usize> {
    starts[number]..starts.get(number + 1).map_or(len, |next| next - 1)
}

/// How wide a line is likely to be, in columns.
fn columns(line: &str) -> usize {
    if line.is_ascii() && !line.contains('\t') {
        return line.len();
    }
    line.chars().map(|ch| match ch { '\t' => 4, '\u{1100}'.. => 2, _ => 1 }).sum()
}

pub(crate) struct CodeText {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    /// The cursor, whose place must be known even while it is off screen.
    cursor: usize,
    layout: CodeLayout,
}

impl CodeText {
    pub(crate) fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), highlights: Vec::new(), cursor: 0, layout: CodeLayout::default() }
    }

    /// The highlights must be in order and must not overlap.
    pub(crate) fn highlights(mut self, highlights: Vec<(Range<usize>, HighlightStyle)>) -> Self {
        self.highlights = highlights;
        self
    }

    pub(crate) fn cursor(mut self, cursor: usize) -> Self {
        self.cursor = cursor;
        self
    }

    pub(crate) fn layout(&self) -> FieldLayout {
        FieldLayout::Code(self.layout.clone())
    }

    fn shape(&self, range: Range<usize>, style: &TextStyle, window: &Window) -> ShapedLine {
        let first = self.highlights.partition_point(|(highlight, _)| highlight.end <= range.start);
        let mut runs = Vec::new();
        let mut done = range.start;
        for (highlight, look) in &self.highlights[first..] {
            let (start, end) = (highlight.start.max(done), highlight.end.min(range.end));
            if start >= range.end {
                break;
            }
            if start > done {
                runs.push(style.to_run(start - done));
            }
            if end > start {
                runs.push(style.clone().highlight(*look).to_run(end - start));
                done = end;
            }
        }
        if done < range.end {
            runs.push(style.to_run(range.end - done));
        }
        shape(&self.text[range], &runs, style, window)
    }

    /// Lays out a line. Of a long one, only the pieces between these two edges, and those whose
    /// width cannot be known without it.
    fn line(&self, range: Range<usize>, shown: Range<Pixels>, style: &TextStyle, window: &Window) -> Line {
        if range.len() <= PIECE {
            let len = range.len();
            let shape = self.shape(range, style, window);
            return Line(vec![Piece { start: 0, len, x: px(0.), width: shape.width, shape: Some(shape) }]);
        }
        let average = |text: &str| shape(text, &[style.to_run(text.len())], style, window).width / text.len() as f32;
        let (narrow, wide) = (average(&"i".repeat(64)), average(&"W".repeat(64)));
        let same_width = (narrow - wide).abs() < px(0.001);
        let text = &self.text[range.clone()];
        let (mut pieces, mut start, mut x) = (Vec::with_capacity(text.len() / PIECE + 1), 0, px(0.));
        while start < text.len() {
            let end = piece_end(text, start);
            let known = same_width && text.as_bytes()[start..end].iter().all(|byte| matches!(byte, b' '..=b'~'));
            let width = narrow * (end - start) as f32;
            let shape = (!known || x < shown.end && x + width > shown.start)
                .then(|| self.shape(range.start + start..range.start + end, style, window));
            let width = shape.as_ref().map_or(width, |shape| shape.width);
            pieces.push(Piece { start, len: end - start, x, width, shape });
            (start, x) = (end, x + width);
        }
        Line(pieces)
    }
}

fn shape(text: &str, runs: &[gpui::TextRun], style: &TextStyle, window: &Window) -> ShapedLine {
    let size = style.font_size.to_pixels(window.rem_size());
    window.text_system().shape_line(text.to_owned().into(), size, runs, None)
}

pub(crate) struct Measured {
    starts: Vec<usize>,
    style: TextStyle,
    line_height: Pixels,
}

impl IntoElement for CodeText {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for CodeText {
    type RequestLayoutState = Option<Measured>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut gpui::App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height.to_pixels(font_size.into(), window.rem_size());
        let starts = line_starts(&self.text);
        let range = |number| line_range(&starts, self.text.len(), number);
        let widest = (0..starts.len()).max_by_key(|&number| columns(&self.text[range(number)])).unwrap_or(0);
        let line = self.line(range(widest), px(0.)..px(0.), &style, window);
        let size = gpui::size(line.width().ceil(), line_height * starts.len() as f32);
        let id = window.request_measured_layout(Style::default(), move |_, _: gpui::Size<AvailableSpace>, _, _| size);
        (id, Some(Measured { starts, style, line_height }))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        measured: &mut Self::RequestLayoutState,
        window: &mut Window,
        _: &mut gpui::App,
    ) {
        let Some(Measured { starts, style, line_height }) = measured.take() else {
            return;
        };
        let shown = window.content_mask().bounds;
        let number = |y: Pixels| ((y - bounds.top()) / line_height).max(0.) as usize;
        let around = |first: usize, last: usize| first.saturating_sub(1)..(last + 2).min(starts.len());
        let cursor = line_at(&starts, self.cursor);
        let mut wanted: Vec<usize> =
            around(number(shown.top()), number(shown.bottom())).chain(around(cursor, cursor)).collect();
        wanted.sort_unstable();
        wanted.dedup();
        let len = self.text.len();
        let lines = wanted
            .into_iter()
            .map(|number| {
                let shown = shown.left() - bounds.left()..shown.right() - bounds.left();
                (number, self.line(line_range(&starts, len, number), shown, &style, window))
            })
            .collect();
        self.layout.0.replace(Some(Painted { bounds, line_height, len, starts, lines }));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        if let Some(painted) = self.layout.0.borrow().as_ref() {
            for (number, line) in &painted.lines {
                for (x, shape) in line.0.iter().filter_map(|piece| Some((piece.x, piece.shape.as_ref()?))) {
                    let origin = gpui::point(painted.bounds.left() + x, painted.top(*number));
                    let _ = shape.paint_background(origin, painted.line_height, window, cx);
                    let _ = shape.paint(origin, painted.line_height, window, cx);
                }
            }
        }
    }
}
