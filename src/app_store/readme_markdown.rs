//! Markdown → ratatui renderer for the App Store README viewer.
//!
//! Handles what READMEs actually use: headings, lists, task lists, tables, code
//! blocks, block quotes and GitHub alerts, plus the inline HTML many READMEs open
//! with (centered `<div>`s, `<img>` badges, `<details>`).

use pulldown_cmark::{Alignment, BlockQuoteKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const TEXT: Color = Color::White;
const DIM: Color = Color::DarkGray;
const CODE_FG: Color = Color::Green;
const INLINE_CODE_FG: Color = Color::Yellow;
const INLINE_CODE_BG: Color = Color::Rgb(40, 40, 40);
const LINK: Color = Color::LightBlue;
const BULLET: Color = Color::Yellow;
const BULLETS: [&str; 3] = ["•", "◦", "▪"];

pub fn render_markdown(src: &str, width: usize, accent: Color) -> Vec<Line<'static>> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    opts.insert(Options::ENABLE_GFM);
    let mut r = Renderer::new(width.max(10), accent);
    for event in Parser::new_ext(src, opts) {
        r.event(event);
    }
    r.finish()
}

fn inline_code_style() -> Style {
    Style::default().fg(INLINE_CODE_FG).bg(INLINE_CODE_BG)
}

/// Line prefix contributed by an enclosing block (quote bar, list marker).
struct Prefix {
    first: Vec<Span<'static>>,
    rest: Vec<Span<'static>>,
    width: usize,
    used: bool,
}

impl Prefix {
    fn same(spans: Vec<Span<'static>>) -> Self {
        let width = spans_width(&spans);
        Self { first: spans.clone(), rest: spans, width, used: false }
    }

    fn marker(marker: Span<'static>) -> Self {
        let width = marker.content.width() + 2;
        Self {
            first: vec![Span::raw(" "), marker, Span::raw(" ")],
            rest: vec![Span::raw(" ".repeat(width))],
            width,
            used: false,
        }
    }
}

struct TableBuf {
    aligns: Vec<Alignment>,
    rows: Vec<Vec<Vec<Span<'static>>>>,
    header_rows: usize,
    cell: Option<Vec<Span<'static>>>,
}

struct Renderer {
    width: usize,
    accent: Color,
    out: Vec<Line<'static>>,
    /// Inline content of the block being built
    cur: Vec<Span<'static>>,
    styles: Vec<Style>,
    /// Inline styles opened by HTML tags, popped by tag name
    html_styles: Vec<(String, Style)>,
    prefixes: Vec<Prefix>,
    /// Next number for each open list; None for bullet lists
    lists: Vec<Option<u64>>,
    need_blank: bool,
    code: Option<String>,
    image_alt: Option<String>,
    table: Option<TableBuf>,
    in_metadata: bool,
    in_html_comment: bool,
    /// Start of an HTML tag that continues in the next event
    html_pending: String,
}

impl Renderer {
    fn new(width: usize, accent: Color) -> Self {
        Self {
            width,
            accent,
            out: Vec::new(),
            cur: Vec::new(),
            styles: Vec::new(),
            html_styles: Vec::new(),
            prefixes: Vec::new(),
            lists: Vec::new(),
            need_blank: false,
            code: None,
            image_alt: None,
            table: None,
            in_metadata: false,
            in_html_comment: false,
            html_pending: String::new(),
        }
    }

    fn style(&self) -> Style {
        let base = Style::default().fg(TEXT);
        let s = self.styles.iter().fold(base, |acc, s| acc.patch(*s));
        self.html_styles.iter().fold(s, |acc, (_, s)| acc.patch(*s))
    }

    fn heading_style(&self, level: usize) -> Style {
        let s = Style::default().add_modifier(Modifier::BOLD);
        if level <= 3 { s.fg(self.accent) } else { s.fg(TEXT) }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if let Some(code) = self.code.as_mut() {
                    code.push_str(&text);
                } else {
                    self.text(&text, self.style());
                }
            }
            Event::Code(text) => self.text(&text, self.style().patch(inline_code_style())),
            Event::InlineMath(text) | Event::DisplayMath(text) => self.text(&text, inline_code_style()),
            Event::Html(html) | Event::InlineHtml(html) => self.html(&html),
            Event::FootnoteReference(label) => self.text(&format!("[{label}]"), Style::default().fg(DIM)),
            Event::SoftBreak => self.text(" ", self.style()),
            Event::HardBreak => self.hard_break(),
            Event::Rule => {
                self.flush();
                self.blank_if_needed();
                self.push_rule('─', Style::default().fg(DIM));
                self.need_blank = true;
            }
            Event::TaskListMarker(done) => {
                let (mark, color) = if done { ("☑ ", Color::Green) } else { ("☐ ", DIM) };
                self.text(mark, Style::default().fg(color));
            }
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.styles.push(self.heading_style(level as usize));
            }
            Tag::BlockQuote(kind) => {
                self.flush();
                self.blank_if_needed();
                let color = quote_color(kind);
                self.prefixes.push(Prefix::same(vec![Span::styled("▌ ", Style::default().fg(color))]));
                if let Some(kind) = kind {
                    let title = Style::default().fg(color).add_modifier(Modifier::BOLD);
                    self.cur.push(Span::styled(quote_title(kind), title));
                    self.flush();
                }
            }
            Tag::CodeBlock(_) => {
                self.flush();
                self.code = Some(String::new());
            }
            Tag::List(start) => {
                self.flush();
                if self.lists.is_empty() {
                    self.blank_if_needed();
                }
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                let depth = self.lists.len().max(1);
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}.");
                        *n += 1;
                        m
                    }
                    _ => BULLETS[(depth - 1) % BULLETS.len()].to_string(),
                };
                self.prefixes.push(Prefix::marker(Span::styled(marker, Style::default().fg(BULLET))));
            }
            Tag::FootnoteDefinition(label) => {
                self.flush();
                self.blank_if_needed();
                let marker = Span::styled(format!("[{label}]"), Style::default().fg(DIM));
                self.prefixes.push(Prefix::marker(marker));
            }
            Tag::Table(aligns) => {
                self.flush();
                self.table = Some(TableBuf { aligns, rows: Vec::new(), header_rows: 0, cell: None });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = self.table.as_mut() {
                    t.rows.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some(t) = self.table.as_mut() {
                    t.cell = Some(Vec::new());
                }
            }
            Tag::Emphasis => self.styles.push(Style::default().add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.styles.push(Style::default().add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => self.styles.push(Style::default().add_modifier(Modifier::CROSSED_OUT)),
            Tag::Link { .. } => {
                self.styles.push(Style::default().fg(LINK).add_modifier(Modifier::UNDERLINED));
            }
            Tag::Image { .. } => self.image_alt = Some(String::new()),
            Tag::MetadataBlock(_) => self.in_metadata = true,
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => {
                self.html_pending.clear();
                self.flush();
                self.html_styles.clear();
                self.need_blank = true;
            }
            TagEnd::Heading(level) => {
                self.flush();
                self.styles.pop();
                match level {
                    HeadingLevel::H1 => self.push_rule('━', Style::default().fg(self.accent)),
                    HeadingLevel::H2 => self.push_rule('─', Style::default().fg(DIM)),
                    _ => {}
                }
                self.need_blank = true;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.prefixes.pop();
                self.need_blank = true;
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                self.code_block(&code);
                self.need_blank = true;
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.need_blank = true;
                }
            }
            TagEnd::Item => {
                self.flush();
                self.prefixes.pop();
            }
            TagEnd::FootnoteDefinition => {
                self.flush();
                self.prefixes.pop();
                self.need_blank = true;
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    self.render_table(t);
                }
                self.need_blank = true;
            }
            TagEnd::TableHead => {
                if let Some(t) = self.table.as_mut() {
                    t.header_rows = t.rows.len();
                }
            }
            TagEnd::TableCell => {
                if let Some(t) = self.table.as_mut() {
                    let cell = t.cell.take().unwrap_or_default();
                    if let Some(row) = t.rows.last_mut() {
                        row.push(cell);
                    }
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                self.styles.pop();
            }
            TagEnd::Image => {
                if let Some(alt) = self.image_alt.take() {
                    self.image(alt.trim());
                }
            }
            TagEnd::MetadataBlock(_) => self.in_metadata = false,
            _ => {}
        }
    }

    fn text(&mut self, text: &str, style: Style) {
        if self.in_metadata {
            return;
        }
        if let Some(alt) = self.image_alt.as_mut() {
            alt.push_str(text);
            return;
        }
        let span = Span::styled(text.to_string(), style);
        match self.table.as_mut().and_then(|t| t.cell.as_mut()) {
            Some(cell) => cell.push(span),
            None => self.cur.push(span),
        }
    }

    fn image(&mut self, alt: &str) {
        let label = if alt.is_empty() { "image" } else { alt };
        if !self.cur_ends_with_space() {
            self.text(" ", self.style());
        }
        self.text(&format!("▣ {label}"), Style::default().fg(DIM));
    }

    fn cur_ends_with_space(&self) -> bool {
        self.cur.last().is_none_or(|s| s.content.ends_with(' '))
    }

    fn hard_break(&mut self) {
        if self.table.as_ref().is_some_and(|t| t.cell.is_some()) {
            self.text(" ", self.style());
        } else {
            self.flush();
        }
    }

    fn prefix_width(&self) -> usize {
        self.prefixes.iter().map(|p| p.width).sum()
    }

    fn take_prefix(&mut self) -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        for p in &mut self.prefixes {
            if p.used {
                spans.extend(p.rest.iter().cloned());
            } else {
                spans.extend(p.first.iter().cloned());
                p.used = true;
            }
        }
        spans
    }

    fn blank_if_needed(&mut self) {
        if self.need_blank && !self.out.is_empty() {
            let spans: Vec<Span<'static>> = self.prefixes.iter().flat_map(|p| p.rest.iter().cloned()).collect();
            self.out.push(Line::from(spans));
        }
        self.need_blank = false;
    }

    /// Wrap the pending inline content into lines.
    fn flush(&mut self) {
        if self.cur.iter().all(|s| s.content.trim().is_empty()) {
            self.cur.clear();
            return;
        }
        let spans = std::mem::take(&mut self.cur);
        self.blank_if_needed();
        let avail = self.width.saturating_sub(self.prefix_width()).max(1);
        for line in wrap_spans(&spans, avail) {
            let mut l = self.take_prefix();
            l.extend(line);
            self.out.push(Line::from(l));
        }
    }

    fn push_rule(&mut self, ch: char, style: Style) {
        let w = self.width.saturating_sub(self.prefix_width()).max(1);
        let mut spans = self.take_prefix();
        spans.push(Span::styled(ch.to_string().repeat(w), style));
        self.out.push(Line::from(spans));
    }

    fn code_block(&mut self, code: &str) {
        self.blank_if_needed();
        let gutter = Style::default().fg(DIM);
        let avail = self.width.saturating_sub(self.prefix_width() + 2).max(1);
        let code = code.strip_suffix('\n').unwrap_or(code);
        for raw in code.split('\n') {
            let line = raw.trim_end_matches('\r').replace('\t', "    ");
            for chunk in hard_wrap(&line, avail) {
                let mut spans = self.take_prefix();
                spans.push(Span::styled("│ ", gutter));
                spans.push(Span::styled(chunk, Style::default().fg(CODE_FG)));
                self.out.push(Line::from(spans));
            }
        }
    }

    fn render_table(&mut self, t: TableBuf) {
        let cols = t.rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        self.blank_if_needed();
        let avail = self.width.saturating_sub(self.prefix_width());
        let mut widths: Vec<usize> = (0..cols)
            .map(|c| t.rows.iter().filter_map(|r| r.get(c)).map(|cell| spans_width(cell)).max().unwrap_or(0).max(1))
            .collect();
        // Each column costs "│ " + " ", plus the closing "│"
        fit_widths(&mut widths, avail.saturating_sub(cols * 3 + 1));

        let border = Style::default().fg(DIM);
        let rule = |l: &str, m: &str, r: &str| {
            let middle: Vec<String> = widths.iter().map(|w| "─".repeat(w + 2)).collect();
            format!("{l}{}{r}", middle.join(m))
        };
        let (top, sep, bottom) = (rule("┌", "┬", "┐"), rule("├", "┼", "┤"), rule("└", "┴", "┘"));

        let mut spans = self.take_prefix();
        spans.push(Span::styled(top, border));
        self.out.push(Line::from(spans));
        for (i, row) in t.rows.iter().enumerate() {
            let header = i < t.header_rows;
            let wrapped: Vec<Vec<Vec<Span<'static>>>> = (0..cols)
                .map(|c| {
                    let mut cell = row.get(c).cloned().unwrap_or_default();
                    if header {
                        for s in &mut cell {
                            s.style = s.style.add_modifier(Modifier::BOLD);
                        }
                    }
                    wrap_spans(&cell, widths[c])
                })
                .collect();
            let height = wrapped.iter().map(|w| w.len()).max().unwrap_or(1);
            for li in 0..height {
                let mut spans = self.take_prefix();
                spans.push(Span::styled("│", border));
                for c in 0..cols {
                    let content = wrapped[c].get(li).cloned().unwrap_or_default();
                    let pad = widths[c].saturating_sub(spans_width(&content));
                    let (left, right) = match t.aligns.get(c) {
                        Some(Alignment::Right) => (pad, 0),
                        Some(Alignment::Center) => (pad / 2, pad - pad / 2),
                        _ => (0, pad),
                    };
                    spans.push(Span::raw(" ".repeat(left + 1)));
                    spans.extend(content);
                    spans.push(Span::raw(" ".repeat(right + 1)));
                    spans.push(Span::styled("│", border));
                }
                self.out.push(Line::from(spans));
            }
            if i + 1 == t.header_rows && t.rows.len() > t.header_rows {
                let mut spans = self.take_prefix();
                spans.push(Span::styled(sep.clone(), border));
                self.out.push(Line::from(spans));
            }
        }
        let mut spans = self.take_prefix();
        spans.push(Span::styled(bottom, border));
        self.out.push(Line::from(spans));
    }

    /// Raw HTML: drop comments and tags, keep text, and render the few tags READMEs
    /// rely on for layout.
    fn html(&mut self, html: &str) {
        let mut buf = std::mem::take(&mut self.html_pending);
        buf.push_str(html);
        let mut rest: &str = &buf;
        loop {
            if self.in_html_comment {
                match rest.find("-->") {
                    Some(i) => {
                        rest = &rest[i + 3..];
                        self.in_html_comment = false;
                    }
                    None => return,
                }
            }
            let Some(lt) = rest.find('<') else {
                self.html_text(rest);
                return;
            };
            self.html_text(&rest[..lt]);
            rest = &rest[lt..];
            if let Some(after) = rest.strip_prefix("<!--") {
                self.in_html_comment = true;
                rest = after;
                continue;
            }
            match rest.find('>') {
                Some(gt) => {
                    self.html_tag(&rest[1..gt]);
                    rest = &rest[gt + 1..];
                }
                None => {
                    // Attributes spread over several lines arrive as separate events
                    if rest.len() < 4096 {
                        self.html_pending = rest.to_string();
                    }
                    return;
                }
            }
        }
    }

    fn html_text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let decoded = decode_entities(raw);
        // HTML collapses whitespace, including newlines, into single spaces
        let mut collapsed = String::with_capacity(decoded.len());
        let mut last_space = self.cur_ends_with_space();
        for ch in decoded.chars() {
            if ch.is_whitespace() && ch != '\u{a0}' {
                if !last_space {
                    collapsed.push(' ');
                    last_space = true;
                }
            } else {
                collapsed.push(ch);
                last_space = false;
            }
        }
        if !collapsed.is_empty() {
            self.text(&collapsed, self.style());
        }
    }

    fn html_tag(&mut self, inner: &str) {
        let inner = inner.trim();
        let closing = inner.starts_with('/');
        let body = inner.trim_start_matches('/');
        let name = body
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match name.as_str() {
            "br" => self.hard_break(),
            "img" if !closing => {
                let alt = html_attr(body, "alt").map(|a| decode_entities(a.trim())).unwrap_or_default();
                self.image(&alt);
            }
            "hr" => {
                self.flush();
                self.blank_if_needed();
                self.push_rule('─', Style::default().fg(DIM));
                self.need_blank = true;
            }
            "p" | "div" | "center" | "details" | "section" | "table" | "thead" | "tbody" | "tr" | "ul"
            | "ol" | "blockquote" | "pre" | "picture" | "dl" | "dt" | "dd" => {
                self.flush();
                if name == "p" && closing {
                    self.need_blank = true;
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                if closing {
                    self.pop_html_style(&name);
                    self.need_blank = true;
                } else {
                    let level = name[1..].parse::<usize>().unwrap_or(6);
                    self.html_styles.push((name.clone(), self.heading_style(level)));
                }
            }
            "summary" => {
                self.flush();
                if closing {
                    self.pop_html_style(&name);
                } else {
                    self.html_styles.push((name.clone(), Style::default().add_modifier(Modifier::BOLD)));
                    self.text("▸ ", Style::default().fg(self.accent));
                }
            }
            "li" => {
                self.flush();
                if !closing {
                    self.text("• ", Style::default().fg(BULLET));
                }
            }
            "td" | "th" if closing => self.text("  ", self.style()),
            "b" | "strong" => self.toggle_html_style(&name, closing, Style::default().add_modifier(Modifier::BOLD)),
            "i" | "em" => self.toggle_html_style(&name, closing, Style::default().add_modifier(Modifier::ITALIC)),
            "s" | "del" | "strike" => {
                self.toggle_html_style(&name, closing, Style::default().add_modifier(Modifier::CROSSED_OUT))
            }
            "code" | "kbd" | "tt" | "samp" => self.toggle_html_style(&name, closing, inline_code_style()),
            "a" => self.toggle_html_style(&name, closing, Style::default().fg(LINK).add_modifier(Modifier::UNDERLINED)),
            _ => {}
        }
    }

    fn toggle_html_style(&mut self, name: &str, closing: bool, style: Style) {
        if closing {
            self.pop_html_style(name);
        } else {
            self.html_styles.push((name.to_string(), style));
        }
    }

    fn pop_html_style(&mut self, name: &str) {
        if let Some(i) = self.html_styles.iter().rposition(|(n, _)| n == name) {
            self.html_styles.remove(i);
        }
    }

    fn finish(mut self) -> Vec<Line<'static>> {
        self.flush();
        if let Some(code) = self.code.take() {
            self.code_block(&code);
        }
        if let Some(t) = self.table.take() {
            self.render_table(t);
        }
        while self.out.last().is_some_and(|l| l.spans.iter().all(|s| s.content.trim().is_empty())) {
            self.out.pop();
        }
        self.out
    }
}

fn quote_color(kind: Option<BlockQuoteKind>) -> Color {
    match kind {
        None => DIM,
        Some(BlockQuoteKind::Note) => Color::LightBlue,
        Some(BlockQuoteKind::Tip) => Color::Green,
        Some(BlockQuoteKind::Important) => Color::Magenta,
        Some(BlockQuoteKind::Warning) => Color::Yellow,
        Some(BlockQuoteKind::Caution) => Color::Red,
        #[allow(unreachable_patterns)]
        Some(_) => DIM,
    }
}

fn quote_title(kind: BlockQuoteKind) -> &'static str {
    match kind {
        BlockQuoteKind::Note => "Note",
        BlockQuoteKind::Tip => "Tip",
        BlockQuoteKind::Important => "Important",
        BlockQuoteKind::Warning => "Warning",
        BlockQuoteKind::Caution => "Caution",
        #[allow(unreachable_patterns)]
        _ => "Note",
    }
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| s.content.width()).sum()
}

/// Shrink the widest columns until the table fits.
fn fit_widths(widths: &mut [usize], budget: usize) {
    let min = if budget >= widths.len() * 3 { 3 } else { 1 };
    while widths.iter().sum::<usize>() > budget {
        let Some((i, w)) = widths.iter().copied().enumerate().max_by_key(|(_, w)| *w) else { break };
        if w <= min {
            break;
        }
        widths[i] -= 1;
    }
}

/// A word or a run of spaces, possibly spanning several styles.
struct Unit {
    pieces: Vec<(String, Style)>,
    width: usize,
    space: bool,
}

fn units(spans: &[Span<'static>]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for span in spans {
        for ch in span.content.chars() {
            let space = matches!(ch, ' ' | '\t' | '\n' | '\r');
            let ch = if space { ' ' } else { ch };
            if out.last().is_none_or(|u| u.space != space) {
                out.push(Unit { pieces: Vec::new(), width: 0, space });
            }
            let Some(unit) = out.last_mut() else { continue };
            match unit.pieces.last_mut() {
                Some((text, style)) if *style == span.style => text.push(ch),
                _ => unit.pieces.push((ch.to_string(), span.style)),
            }
            unit.width += ch.width().unwrap_or(0);
        }
    }
    out
}

fn push_piece(line: &mut Vec<Span<'static>>, text: String, style: Style) {
    if let Some(last) = line.last_mut() {
        if last.style == style {
            last.content.to_mut().push_str(&text);
            return;
        }
    }
    line.push(Span::styled(text, style));
}

fn trim_trailing_spaces(line: &mut Vec<Span<'static>>) {
    while let Some(last) = line.last() {
        let kept = last.content.trim_end_matches(' ').len();
        if kept == 0 {
            line.pop();
            continue;
        }
        if kept < last.content.len() {
            let text = last.content[..kept].to_string();
            if let Some(last) = line.last_mut() {
                last.content = text.into();
            }
        }
        break;
    }
}

/// Greedy word wrap that keeps span styles and measures display width.
fn wrap_spans(spans: &[Span<'static>], width: usize) -> Vec<Vec<Span<'static>>> {
    let width = width.max(1);
    let mut lines: Vec<Vec<Span<'static>>> = Vec::new();
    let mut line: Vec<Span<'static>> = Vec::new();
    let mut line_w = 0usize;
    for unit in units(spans) {
        if unit.space {
            if line_w == 0 {
                continue;
            }
            if line_w + unit.width >= width {
                lines.push(std::mem::take(&mut line));
                line_w = 0;
                continue;
            }
            for (text, style) in unit.pieces {
                push_piece(&mut line, text, style);
            }
            line_w += unit.width;
            continue;
        }
        if line_w + unit.width > width && line_w > 0 {
            trim_trailing_spaces(&mut line);
            lines.push(std::mem::take(&mut line));
            line_w = 0;
        }
        if unit.width > width {
            // A word longer than the line (URLs) is split wherever it has to be
            for (text, style) in unit.pieces {
                for ch in text.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if line_w + cw > width && line_w > 0 {
                        lines.push(std::mem::take(&mut line));
                        line_w = 0;
                    }
                    push_piece(&mut line, ch.to_string(), style);
                    line_w += cw;
                }
            }
        } else {
            for (text, style) in unit.pieces {
                push_piece(&mut line, text, style);
            }
            line_w += unit.width;
        }
    }
    trim_trailing_spaces(&mut line);
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

fn hard_wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            w = 0;
        }
        cur.push(ch);
        w += cw;
    }
    out.push(cur);
    out
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let decoded = rest[1..].find(';').map(|e| e + 1).filter(|e| *e <= 10).and_then(|end| {
            let ch = match &rest[1..end] {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "copy" => Some('©'),
                "middot" => Some('·'),
                "bull" => Some('•'),
                n if n.starts_with("#x") || n.starts_with("#X") => {
                    u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32)
                }
                n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            }?;
            Some((ch, end))
        });
        match decoded {
            Some((ch, end)) => {
                out.push(ch);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Value of an attribute inside a tag body such as `img src="x" alt="y"`.
fn html_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(name) {
        let start = from + pos;
        from = start + name.len();
        if start == 0 || !lower.as_bytes()[start - 1].is_ascii_whitespace() {
            continue;
        }
        let after = lower[from..].trim_start();
        if !after.starts_with('=') {
            continue;
        }
        let value = tag[lower.len() - after.len() + 1..].trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or(""),
            _ => value.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or(""),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(md: &str, width: usize) -> Vec<String> {
        render_markdown(md, width, Color::Cyan)
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
            .collect()
    }

    #[test]
    fn headings_get_rules_and_accent_colour() {
        let lines = render_markdown("# Title\n\nBody", 20, Color::Cyan);
        assert_eq!(lines[0].spans[0].content, "Title");
        assert_eq!(lines[0].spans[0].style.fg, Some(Color::Cyan));
        assert!(lines[0].spans[0].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(lines[1].spans[0].content, "━".repeat(20));
        assert_eq!(render("# Title\n\nBody", 20)[3], "Body");
    }

    #[test]
    fn wraps_to_width_keeping_words_whole() {
        let text = "The quick brown fox jumps over the lazy dog and keeps running far away";
        let lines = render(text, 16);
        assert!(lines.len() > 3);
        for line in &lines {
            assert!(line.width() <= 16, "{line:?} is wider than 16");
            assert!(!line.ends_with(' '));
        }
        assert_eq!(lines.join(" "), text);
    }

    #[test]
    fn lists_tasks_and_nesting() {
        let lines = render("- one\n- two\n  - nested\n\n1. first\n2. second\n\n- [x] done\n- [ ] todo", 40);
        assert_eq!(lines[0], " • one");
        assert_eq!(lines[1], " • two");
        assert_eq!(lines[2], "    ◦ nested");
        assert!(lines.contains(&" 1. first".to_string()));
        assert!(lines.contains(&" 2. second".to_string()));
        assert!(lines.contains(&" • ☑ done".to_string()));
        assert!(lines.contains(&" • ☐ todo".to_string()));
    }

    #[test]
    fn code_blocks_use_a_gutter_and_hard_wrap() {
        let lines = render("```rust\nfn main() {}\nlet x = \"0123456789012345678901234567890\";\n```", 20);
        assert_eq!(lines[0], "│ fn main() {}");
        assert!(lines.iter().all(|l| l.starts_with("│ ") && l.width() <= 20));
    }

    #[test]
    fn tables_are_boxed_and_fit_the_width() {
        let md = "| Key | Action |\n|:---|---:|\n| q | Quit the application right now |\n| j | Down |";
        let lines = render(md, 30);
        assert!(lines[0].starts_with('┌') && lines[0].ends_with('┐'));
        assert!(lines[1].contains("Key") && lines[1].contains("Action"));
        assert!(lines[2].starts_with('├'));
        assert!(lines.last().is_some_and(|l| l.starts_with('└')));
        assert!(lines.iter().all(|l| l.width() <= 30), "{lines:#?}");
    }

    #[test]
    fn html_is_reduced_to_text_images_and_breaks() {
        let md = "<div align=\"center\">\n<!-- hidden\ncomment -->\n<img src=\"logo.png\"\n     alt=\"Logo &amp; name\">\n<h1>My&nbsp;App</h1>\n</div>\n\nAfter<br>break";
        let lines = render(md, 40);
        let joined = lines.join("\n");
        assert!(!joined.contains("hidden") && !joined.contains('<'), "{joined}");
        assert!(joined.contains("▣ Logo & name"), "{joined}");
        assert!(lines.iter().any(|l| l.trim() == "My App"), "{joined}");
        assert!(lines.contains(&"After".to_string()) && lines.contains(&"break".to_string()), "{joined}");
    }

    #[test]
    fn quotes_and_alerts_get_a_bar() {
        let lines = render("> [!WARNING]\n> Careful now\n\n> plain quote", 40);
        assert_eq!(lines[0], "▌ Warning");
        assert_eq!(lines[1], "▌ Careful now");
        assert_eq!(lines[2], "");
        assert_eq!(lines[3], "▌ plain quote");
    }

    #[test]
    fn images_and_links_render_inline() {
        let lines = render_markdown("[![CI](badge.svg)](ci) see [docs](https://x.y)", 60, Color::Cyan);
        let text: String = lines[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "▣ CI see docs");
        let link = lines[0].spans.iter().find(|s| s.content == "docs").expect("link span");
        assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn entities_decode() {
        assert_eq!(decode_entities("a &lt;b&gt; &#65;&#x42; &bogus; &"), "a <b> AB &bogus; &");
    }
}
