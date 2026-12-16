use crate::find::FindState;
use crate::{TerminalView, colors::ensure_contrast};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Point as TermPoint},
    term::cell::{Cell, Flags},
    vte::ansi::{CursorShape, NamedColor},
};
use gpui::{
    App, Bounds, ContentMask, ElementId, ElementInputHandler, Entity, Font, FontWeight,
    GlobalElementId, InspectorElementId, LayoutId, PaintQuad, Pixels, Point, ShapedLine,
    StrikethroughStyle, Style, TextRun, UnderlineStyle, Window, fill, font, point, prelude::*, px,
    relative, size,
};
use herdr_design::Color;
use std::{collections::BTreeMap, sync::Arc};
use unicode_width::UnicodeWidthChar;

/// GPU-painted terminal grid. Layout measures its font, prepaint builds batched
/// cell runs, and paint submits quads/text under the viewport's content mask.
pub struct TerminalElement {
    view: Entity<TerminalView>,
}
impl TerminalElement {
    pub fn new(view: Entity<TerminalView>) -> Self {
        Self { view }
    }
}

pub struct TerminalFrame {
    backgrounds: Vec<PaintQuad>,
    text: Vec<(Point<Pixels>, ShapedLine)>,
    foregrounds: Vec<PaintQuad>,
    cursor_text: Vec<(Point<Pixels>, ShapedLine)>,
    veil: Option<PaintQuad>,
    overlays: Vec<PaintQuad>,
    labels: Vec<(Point<Pixels>, ShapedLine)>,
    line_height: Pixels,
}
impl TerminalFrame {
    fn new(line_height: Pixels) -> Self {
        Self {
            backgrounds: Vec::new(),
            text: Vec::new(),
            foregrounds: Vec::new(),
            cursor_text: Vec::new(),
            veil: None,
            overlays: Vec::new(),
            labels: Vec::new(),
            line_height,
        }
    }
    fn paint_content(&self, window: &mut Window, cx: &mut App) {
        for quad in &self.backgrounds {
            window.paint_quad(quad.clone());
        }
        for (origin, line) in &self.text {
            let _ = line.paint(
                *origin,
                self.line_height,
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        for quad in &self.foregrounds {
            window.paint_quad(quad.clone());
        }
        for (origin, line) in &self.cursor_text {
            let _ = line.paint(
                *origin,
                self.line_height,
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
    fn paint_overlays(&self, window: &mut Window, cx: &mut App) {
        if let Some(veil) = &self.veil {
            window.paint_quad(veil.clone());
        }
        for quad in &self.overlays {
            window.paint_quad(quad.clone());
        }
        for (origin, line) in &self.labels {
            let _ = line.paint(*origin, px(24.), gpui::TextAlign::Left, None, window, cx);
        }
    }
}

/// The cursor is rebuilt every prepaint so cursor blinking reuses the cached
/// grid frame instead of rescanning and reshaping the whole terminal.
struct TerminalCursor {
    quads: Vec<PaintQuad>,
    text: Vec<(Point<Pixels>, ShapedLine)>,
    line_height: Pixels,
}
impl TerminalCursor {
    fn new(line_height: Pixels) -> Self {
        Self {
            quads: Vec::new(),
            text: Vec::new(),
            line_height,
        }
    }
    fn paint(&self, window: &mut Window, cx: &mut App) {
        for quad in &self.quads {
            window.paint_quad(quad.clone());
        }
        for (origin, line) in &self.text {
            let _ = line.paint(
                *origin,
                self.line_height,
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

pub struct TerminalPaintState {
    frame: Arc<TerminalFrame>,
    cursor: TerminalCursor,
}
impl Element for TerminalElement {
    type RequestLayoutState = gpui::Size<Pixels>;
    type PrepaintState = TerminalPaintState;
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
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let view = self.view.read(cx);
        let id = window.text_system().resolve_font(&view.font);
        let font_size = px(view.settings.font_size);
        let width = window
            .text_system()
            .advance(id, font_size, 'M')
            .map(|s| s.width)
            .unwrap_or(font_size * 0.6)
            .max(px(1.));
        let line_scale = if (view.settings.line_height - 1.0).abs() < 0.01 {
            1.22
        } else {
            view.settings.line_height
        };
        let height = (window.text_system().ascent(id, font_size)
            + window.text_system().descent(id, font_size).abs())
            * line_scale;
        let cell = size(width, height.ceil().max(px(1.)));
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), cell)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        cell: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> TerminalPaintState {
        self.view.update(cx, |view, _| {
            view.configure(bounds, *cell, window);
            if view.frame_dirty || view.frame_cache.is_none() {
                view.frame_dirty = false;
                view.frame_cache = Some(Arc::new(build_frame(view, window)));
            }
            let frame = view
                .frame_cache
                .as_ref()
                .expect("terminal frame was just built")
                .clone();
            let cursor = build_cursor(view, window);
            TerminalPaintState { frame, cursor }
        })
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        state: &mut TerminalPaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        let view = self.view.downgrade();
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Bubble {
                let _ = view.update(cx, |view, cx| view.mouse_move_outside(event, window, cx));
            }
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            state.frame.paint_content(window, cx);
            state.cursor.paint(window, cx);
            state.frame.paint_overlays(window, cx);
        });
    }
}
pub(crate) fn terminal_font(settings: &herdr_prefs::Settings) -> Font {
    let family = if settings.font_family.is_empty() {
        if cfg!(target_os = "macos") {
            "Menlo"
        } else {
            "monospace"
        }
    } else {
        &settings.font_family
    };
    let mut font = font(family.to_owned());
    // Ligatures must not collapse independently addressable terminal columns.
    font.features = gpui::FontFeatures(std::sync::Arc::new(vec![
        ("calt".into(), 0),
        ("liga".into(), 0),
    ]));
    font.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![
        "MapleMono-CN".into(),
        "Maple Mono CN".into(),
        "MesloLGS NF".into(),
        "JetBrainsMono Nerd Font".into(),
        "Hack Nerd Font".into(),
        "DejaVu Sans Mono for Powerline".into(),
        "FuraMono-Regular Powerline".into(),
        "SF Mono".into(),
        "Menlo".into(),
        "PingFang SC".into(),
        "Apple Color Emoji".into(),
    ]));
    font.weight = FontWeight(settings.font_weight as f32);
    font
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct TextStyleKey {
    color: Color,
    bold: bool,
    italic: bool,
    underline: bool,
    undercurl: bool,
    strikethrough: bool,
}

impl TextStyleKey {
    fn new(color: Color, flags: Flags, hover: bool) -> Self {
        Self {
            color,
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES) || hover,
            undercurl: flags.contains(Flags::UNDERCURL),
            strikethrough: flags.contains(Flags::STRIKEOUT),
        }
    }
}

struct PendingText {
    row: usize,
    col: usize,
    text: String,
    style: TextStyleKey,
}

fn text_run_styled(font: &Font, style: TextStyleKey, len: usize) -> TextRun {
    let mut font = font.clone();
    if style.bold {
        font.weight = FontWeight::BOLD;
    }
    if style.italic {
        font.style = gpui::FontStyle::Italic;
    }
    let color = style.color.to_hsla();
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: style.underline.then_some(UnderlineStyle {
            thickness: px(1.),
            color: Some(color),
            wavy: style.undercurl,
        }),
        strikethrough: style.strikethrough.then_some(StrikethroughStyle {
            thickness: px(1.),
            color: Some(color),
        }),
    }
}

fn text_run(font: &Font, color: Color, flags: Flags, len: usize, hover: bool) -> TextRun {
    text_run_styled(font, TextStyleKey::new(color, flags, hover), len)
}

fn shape(
    text: String,
    run: TextRun,
    font_size: Pixels,
    width: Option<Pixels>,
    window: &Window,
) -> ShapedLine {
    window
        .text_system()
        .shape_line(text.into(), font_size, &[run], width)
}
fn cell_text(cell: &Cell) -> String {
    if cell.flags.contains(Flags::HIDDEN) {
        return String::from(" ");
    }
    let mut text = cell.c.to_string();
    if let Some(zero) = cell.zerowidth() {
        text.extend(zero);
    }
    text
}
fn rect(view: &TerminalView, row: usize, col: usize, width: usize) -> Bounds<Pixels> {
    Bounds::new(
        view.bounds.origin + point(view.cell.width * col as f32, view.cell.height * row as f32),
        size(view.cell.width * width as f32, view.cell.height),
    )
}
fn build_frame(view: &mut TerminalView, window: &Window) -> TerminalFrame {
    let mut frame = TerminalFrame::new(view.cell.height);
    let theme = &view.colors.theme;
    let dynamic = view.session.term.colors();
    let background = view.colors.default_color(NamedColor::Background, dynamic);
    frame
        .backgrounds
        .push(fill(view.bounds, background.to_hsla()));
    let font = view.font.clone();
    let font_size = px(view.settings.font_size);
    if view.copy_mode.is_some() {
        build_copy_frame(view, &font, font_size, window, &mut frame);
    } else {
        let content = view.session.term.renderable_content();
        let offset = content.display_offset;
        let selection = content.selection;
        if view.find.open {
            let key = (
                view.find.revision,
                view.find.selected,
                offset,
                view.session.term.screen_lines(),
            );
            if view.find_visible_key != Some(key) {
                view.find_visible =
                    visible_matches(&view.find, offset, view.session.term.screen_lines());
                view.find_visible_key = Some(key);
            }
        }
        let empty_matches = BTreeMap::new();
        let matches = if view.find.open {
            &view.find_visible
        } else {
            &empty_matches
        };
        let cursor = content.cursor;
        let cols = view.session.term.columns();
        let minimum_contrast = view.settings.minimum_contrast;
        let hover_active = !view.hover_points.is_empty();
        let mut contrast_cache = std::mem::take(&mut view.contrast_cache);
        if contrast_cache.len() > 4096 {
            contrast_cache.clear();
        }
        let mut last_contrast: Option<(Color, Color, Color)> = None;
        let mut bg_run: Option<(usize, usize, usize, Color)> = None;
        let mut text_pending: Option<PendingText> = None;
        for indexed in content.display_iter {
            let p = indexed.point;
            let cell = indexed.cell;
            let row = (p.line.0 + offset as i32) as usize;
            let col = p.column.0;
            let mut fg = view.colors.resolve(cell.fg, dynamic);
            let mut bg = view.colors.resolve(cell.bg, dynamic);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if cell.flags.contains(Flags::DIM) {
                fg = fg.mix(bg, 0.5);
            }
            let base = if cell.flags.contains(Flags::WIDE_CHAR_SPACER) && col > 0 {
                TermPoint::new(p.line, Column(col - 1))
            } else {
                p
            };
            if let Some(active) = matches.get(&base) {
                bg = if *active {
                    theme.warning
                } else {
                    theme.warning.mix(bg, 0.3)
                };
            }
            if selection
                .as_ref()
                .is_some_and(|s| s.contains(p) || s.contains(base))
            {
                bg = theme.selection;
            }
            fg = match last_contrast {
                Some((cached_fg, cached_bg, result)) if cached_fg == fg && cached_bg == bg => {
                    result
                }
                _ => {
                    let result = contrast_cache.get(&(fg, bg)).copied().unwrap_or_else(|| {
                        let adjusted = ensure_contrast(fg, bg, minimum_contrast);
                        contrast_cache.insert((fg, bg), adjusted);
                        adjusted
                    });
                    last_contrast = Some((fg, bg, result));
                    result
                }
            };
            match &mut bg_run {
                Some((r, _, end, color)) if *r == row && *end == col && *color == bg => *end += 1,
                _ => {
                    flush_background(view, &mut frame, &mut bg_run, background);
                    bg_run = Some((row, col, col + 1, bg));
                }
            }
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let hover = hover_active && view.hover_points.contains(&base);
            let style = TextStyleKey::new(fg, cell.flags, hover);
            // Batch simple narrow characters. Complex graphemes are shaped as a
            // whole at their exact grid position and occupy one or two cells.
            let simple = cell.c.is_ascii()
                && cell.zerowidth().is_none()
                && !cell.flags.contains(Flags::WIDE_CHAR);
            if simple {
                let ch = if cell.flags.contains(Flags::HIDDEN) {
                    ' '
                } else {
                    cell.c
                };
                let blank = ch == ' ' && !style.underline && !style.strikethrough;
                if blank {
                    // A plain space paints no glyph; keep it inside a run only
                    // when it separates visible characters, never to start one.
                    if let Some(pending) = &mut text_pending
                        && pending.row == row
                        && pending.col + pending.text.len() == col
                        && pending.style == style
                    {
                        pending.text.push(' ');
                    }
                } else {
                    match &mut text_pending {
                        Some(pending)
                            if pending.row == row
                                && pending.col + pending.text.len() == col
                                && pending.style == style =>
                        {
                            pending.text.push(ch);
                        }
                        _ => {
                            flush_text(
                                view,
                                &mut frame,
                                &mut text_pending,
                                &font,
                                font_size,
                                window,
                            );
                            let mut text = String::with_capacity(16);
                            text.push(ch);
                            text_pending = Some(PendingText {
                                row,
                                col,
                                text,
                                style,
                            });
                        }
                    }
                }
            } else {
                flush_text(
                    view,
                    &mut frame,
                    &mut text_pending,
                    &font,
                    font_size,
                    window,
                );
                let text = cell_text(cell);
                let run = text_run_styled(&font, style, text.len());
                frame.text.push((
                    rect(view, row, col, 1).origin,
                    shape(text, run, font_size, None, window),
                ));
            }
            if col + 1 == cols {
                flush_text(
                    view,
                    &mut frame,
                    &mut text_pending,
                    &font,
                    font_size,
                    window,
                );
            }
        }
        flush_background(view, &mut frame, &mut bg_run, background);
        view.contrast_cache = contrast_cache;
        flush_text(
            view,
            &mut frame,
            &mut text_pending,
            &font,
            font_size,
            window,
        );
        let row = cursor.point.line.0 + offset as i32;
        view.input_origin = rect(view, row.max(0) as usize, cursor.point.column.0, 1).origin;
        if !view.find.open && !view.input.text.is_empty() {
            let text = view.input.text.clone();
            let run = text_run(&font, theme.text, Flags::UNDERLINE, text.len(), false);
            let line = shape(text, run, font_size, None, window);
            let bounds = Bounds::new(
                view.input_origin,
                size(line.width.max(view.cell.width), view.cell.height),
            );
            // Keep the pre-edit and candidate anchor inside the viewport even
            // when composition starts in the terminal's last column.
            view.input_origin.x = view
                .input_origin
                .x
                .min(view.bounds.right() - bounds.size.width)
                .max(view.bounds.left());
            let bounds = Bounds::new(view.input_origin, bounds.size);
            frame.foregrounds.push(fill(bounds, background.to_hsla()));
            let start = line.x_for_index(view.input.selection.start);
            let end = line.x_for_index(view.input.selection.end);
            frame.foregrounds.push(fill(
                Bounds::new(
                    view.input_origin + point(start, px(0.)),
                    size((end - start).max(px(1.)), view.cell.height),
                ),
                if view.input.selection.is_empty() {
                    theme.text
                } else {
                    theme.selection
                }
                .to_hsla(),
            ));
            frame.cursor_text.push((view.input_origin, line.clone()));
            view.input_layout = Some(line);
        } else if !view.find.open {
            view.input_layout = None;
        }
        if offset > 0 {
            let total_lines = view.session.term.grid().total_lines();
            let screen_lines = view.session.term.screen_lines().max(1);
            let history = total_lines.saturating_sub(screen_lines);
            if history > 0 {
                let track_h = (f32::from(view.bounds.size.height) - 8.).max(0.);
                let ratio = screen_lines as f32 / total_lines.max(1) as f32;
                let thumb_h = (track_h * ratio).clamp(22., track_h.max(22.));
                let frac = 1. - (offset as f32 / history as f32).clamp(0., 1.);
                let y = 4. + (track_h - thumb_h).max(0.) * frac;
                let mut thumb = fill(
                    Bounds::new(
                        point(view.bounds.right() - px(6.), view.bounds.top() + px(y)),
                        size(px(4.), px(thumb_h)),
                    ),
                    theme.scrollbar.to_hsla(),
                );
                thumb.corner_radii = px(2.).into();
                frame.overlays.push(thumb);
            }
        }
    }
    if !view.focused {
        frame.veil = Some(fill(view.bounds, background.alpha(0.05).to_hsla()));
    }
    if view.copied_until.is_some() {
        let (bg, fg) = view.colors.theme.inverse();
        let bounds = Bounds::new(
            point(
                view.bounds.center().x - px(36.),
                view.bounds.bottom() - px(38.),
            ),
            size(px(72.), px(26.)),
        );
        let mut pill = fill(bounds, bg.to_hsla());
        pill.corner_radii = px(13.).into();
        frame.overlays.push(pill);
        let text = "Copied".to_string();
        let run = text_run(&font, fg, Flags::empty(), text.len(), false);
        frame.labels.push((
            bounds.origin + point(px(12.), px(1.)),
            shape(text, run, px(12.), None, window),
        ));
    }
    frame
}
fn visible_matches(
    find: &FindState,
    offset: usize,
    screen_lines: usize,
) -> BTreeMap<TermPoint, bool> {
    let first = -(offset as i32);
    let last = first + screen_lines as i32 - 1;
    let mut visible = BTreeMap::new();
    for (index, m) in find.matches.iter().enumerate() {
        let Some(line) = find.snapshot.lines.get(m.line) else {
            continue;
        };
        let Some(points) = line.points.get(m.chars.clone()) else {
            continue;
        };
        if !points
            .iter()
            .any(|point| point.line.0 >= first && point.line.0 <= last)
        {
            continue;
        }
        let active = find.selected == Some(index);
        for point in points {
            if point.line.0 >= first && point.line.0 <= last {
                let entry = visible.entry(*point).or_insert(false);
                *entry |= active;
            }
        }
    }
    visible
}

fn build_cursor(view: &TerminalView, window: &Window) -> TerminalCursor {
    let mut cursor_paint = TerminalCursor::new(view.cell.height);
    if view.copy_mode.is_some() || view.find.open || !view.input.text.is_empty() {
        return cursor_paint;
    }
    let content = view.session.term.renderable_content();
    let offset = content.display_offset as i32;
    let cursor = content.cursor;
    let row = cursor.point.line.0 + offset;
    if row < 0
        || row >= (view.bounds.size.height / view.cell.height).ceil() as i32
        || cursor.shape == CursorShape::Hidden
    {
        return cursor_paint;
    }
    let dynamic = view.session.term.colors();
    let background = view.colors.default_color(NamedColor::Background, dynamic);
    let color = view.colors.default_color(NamedColor::Cursor, dynamic);
    let cell = &view.session.term.grid()[cursor.point];
    let wide = if cell.flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };
    let bounds = rect(view, row as usize, cursor.point.column.0, wide);
    if !view.focused || cursor.shape == CursorShape::HollowBlock {
        let outline_color = if view.focused {
            color
        } else {
            color.alpha(0.45)
        };
        for b in [
            Bounds::new(bounds.origin, size(bounds.size.width, px(1.))),
            Bounds::new(
                point(bounds.left(), bounds.bottom() - px(1.)),
                size(bounds.size.width, px(1.)),
            ),
            Bounds::new(bounds.origin, size(px(1.), bounds.size.height)),
            Bounds::new(
                point(bounds.right() - px(1.), bounds.top()),
                size(px(1.), bounds.size.height),
            ),
        ] {
            cursor_paint.quads.push(fill(b, outline_color.to_hsla()));
        }
    } else if view.blink_on || !view.session.term.cursor_style().blinking {
        let cursor_bounds = match cursor.shape {
            CursorShape::Beam => Bounds::new(bounds.origin, size(px(2.), bounds.size.height)),
            CursorShape::Underline => Bounds::new(
                point(bounds.left(), bounds.bottom() - px(2.)),
                size(bounds.size.width, px(2.)),
            ),
            _ => bounds,
        };
        let mut quad = fill(cursor_bounds, color.to_hsla());
        match cursor.shape {
            CursorShape::Beam => quad.corner_radii = px(1.).into(),
            CursorShape::Underline => {}
            _ => quad.corner_radii = px(2.).into(),
        }
        cursor_paint.quads.push(quad);
        if cursor.shape == CursorShape::Block {
            let text = cell_text(cell);
            let ink = ensure_contrast(background, color, view.settings.minimum_contrast);
            let run = text_run(&view.font, ink, cell.flags, text.len(), false);
            let font_size = px(view.settings.font_size);
            cursor_paint
                .text
                .push((bounds.origin, shape(text, run, font_size, None, window)));
        }
    }
    cursor_paint
}

fn flush_background(
    view: &TerminalView,
    frame: &mut TerminalFrame,
    pending: &mut Option<(usize, usize, usize, Color)>,
    background: Color,
) {
    if let Some((row, start, end, color)) = pending.take()
        && color != background
    {
        frame
            .backgrounds
            .push(fill(rect(view, row, start, end - start), color.to_hsla()));
    }
}
fn flush_text(
    view: &TerminalView,
    frame: &mut TerminalFrame,
    pending: &mut Option<PendingText>,
    font: &Font,
    font_size: Pixels,
    window: &Window,
) {
    if let Some(mut pending) = pending.take() {
        if !pending.style.underline && !pending.style.strikethrough {
            let trimmed_len = pending.text.trim_end_matches(' ').len();
            if trimmed_len == 0 {
                return;
            }
            pending.text.truncate(trimmed_len);
        }
        let run = text_run_styled(font, pending.style, pending.text.len());
        frame.text.push((
            rect(view, pending.row, pending.col, 1).origin,
            shape(pending.text, run, font_size, Some(view.cell.width), window),
        ));
    }
}
fn build_copy_frame(
    view: &mut TerminalView,
    font: &Font,
    font_size: Pixels,
    window: &Window,
    frame: &mut TerminalFrame,
) {
    let rows = (view.bounds.size.height / view.cell.height).floor().max(1.) as usize;
    let mode = view.copy_mode.as_mut().unwrap();
    mode.ensure_visible(rows.saturating_sub(1).max(1));
    let top = mode.top;
    let cursor = (mode.row, mode.col);
    let editing = mode.editing_search;
    let lines: Vec<_> = mode
        .lines
        .iter()
        .enumerate()
        .skip(top)
        .take(rows.saturating_sub(1))
        .map(|(i, l)| (i, l.clone(), mode.selection(i)))
        .collect();
    for (row, line, selection) in lines {
        let mut col = 0;
        for (index, c) in line.chars().enumerate() {
            let width = c.width().unwrap_or(0);
            let bounds = rect(view, row - top, col, width.max(1));
            if selection.as_ref().is_some_and(|r| r.contains(&index)) {
                frame
                    .backgrounds
                    .push(fill(bounds, view.colors.theme.selection.to_hsla()));
            }
            if cursor == (row, index) {
                frame
                    .backgrounds
                    .push(fill(bounds, view.colors.theme.accent.to_hsla()));
            }
            let text = c.to_string();
            let fg = if cursor == (row, index) {
                view.colors.theme.accent_text
            } else {
                view.colors.theme.text
            };
            frame.text.push((
                bounds.origin,
                shape(
                    text.clone(),
                    text_run(font, fg, Flags::empty(), text.len(), false),
                    font_size,
                    None,
                    window,
                ),
            ));
            col += width;
        }
    }
    let text = if editing {
        format!(
            "{}{}",
            if view.copy_mode.as_ref().unwrap().reverse {
                "?"
            } else {
                "/"
            },
            view.input.text
        )
    } else {
        "COPY  h j k l · v/V select · y copy · / search · q exit".into()
    };
    let origin = point(view.bounds.left() + px(8.), view.bounds.bottom() - px(26.));
    frame.overlays.push(fill(
        Bounds::new(
            point(view.bounds.left(), origin.y),
            size(view.bounds.size.width, px(26.)),
        ),
        view.colors.theme.surface.to_hsla(),
    ));
    let line = shape(
        text.clone(),
        text_run(
            font,
            view.colors.theme.text,
            Flags::empty(),
            text.len(),
            false,
        ),
        px(12.),
        None,
        window,
    );
    frame.labels.push((origin, line));
    if editing {
        view.input_origin = origin + point(px(8.), px(0.));
        let text = view.input.text.clone();
        view.input_layout = Some(shape(
            text.clone(),
            text_run(
                font,
                view.colors.theme.text,
                Flags::UNDERLINE,
                text.len(),
                false,
            ),
            px(12.),
            None,
            window,
        ));
    }
}

/// Native input geometry for the Find field, sharing the terminal's IME handler.
pub(crate) struct FindInputElement {
    pub view: Entity<TerminalView>,
}
impl Element for FindInputElement {
    type RequestLayoutState = ();
    type PrepaintState = ShapedLine;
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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = px(160.).into();
        style.size.height = px(24.).into();
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> ShapedLine {
        self.view.update(cx, |view, _| {
            let text = view.input.text.clone();
            let run = text_run(
                &font(".SystemUIFont"),
                view.colors.theme.text,
                if view.input.marked.is_some() {
                    Flags::UNDERLINE
                } else {
                    Flags::empty()
                },
                text.len(),
                false,
            );
            let line = shape(text, run, px(13.), None, window);
            let caret = line.x_for_index(if view.input.reversed {
                view.input.selection.start
            } else {
                view.input.selection.end
            });
            view.input_origin =
                bounds.origin - point((caret - bounds.size.width + px(2.)).max(px(0.)), px(0.));
            view.input_layout = Some(line.clone());
            line
        })
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        line: &mut ShapedLine,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.view.read(cx);
        let origin = view.input_origin;
        let selection = view.input.selection.clone();
        let color = view.colors.theme.selection;
        let caret = view.colors.theme.text;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let start = line.x_for_index(selection.start);
            let end = line.x_for_index(selection.end);
            window.paint_quad(fill(
                Bounds::new(
                    origin + point(start, px(0.)),
                    size((end - start).max(px(1.)), bounds.size.height),
                ),
                if selection.is_empty() { caret } else { color }.to_hsla(),
            ));
            let _ = line.paint(
                origin,
                bounds.size.height,
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }
}
