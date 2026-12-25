//! Text for the code editor. Only the lines on screen are laid out, so a file with tens of thousands
//! of lines is as quick to edit as a short one.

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
    lines: Vec<(usize, ShapedLine)>,
}

impl Painted {
    fn line(&self, number: usize) -> Option<&ShapedLine> {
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
        start
            + self.line(number).map_or(0, |line| match line.index_for_x(x) {
                Some(index) => index,
                None if x < px(0.) => 0,
                None => line.len(),
            })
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
        let size = style.font_size.to_pixels(window.rem_size());
        window.text_system().shape_line(self.text[range].to_owned().into(), size, &runs, None)
    }
}

pub(crate) struct Measured {
    starts: Vec<usize>,
    style: TextStyle,
    line_height: Pixels,
    widest: (usize, ShapedLine),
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
        let line = self.shape(range(widest), &style, window);
        let size = gpui::size(line.width.ceil(), line_height * starts.len() as f32);
        let id = window.request_measured_layout(Style::default(), move |_, _: gpui::Size<AvailableSpace>, _, _| size);
        (id, Some(Measured { starts, style, line_height, widest: (widest, line) }))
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
        let Some(Measured { starts, style, line_height, widest }) = measured.take() else {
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
                let shape = || self.shape(line_range(&starts, len, number), &style, window);
                (number, if number == widest.0 { widest.1.clone() } else { shape() })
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
                let origin = gpui::point(painted.bounds.left(), painted.top(*number));
                let _ = line.paint_background(origin, painted.line_height, window, cx);
                let _ = line.paint(origin, painted.line_height, window, cx);
            }
        }
    }
}
