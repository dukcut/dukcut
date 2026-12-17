use crate::theme::Palette;
use gpui::{prelude::*, *};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

#[derive(Default)]
struct Block {
    text: String,
    spans: Vec<(std::ops::Range<usize>, HighlightStyle)>,
    heading: bool,
    code: bool,
    quote: bool,
    indent: usize,
}
impl Block {
    fn flush(&mut self, root: Div, t: Palette) -> Div {
        let block = std::mem::take(self);
        if block.text.is_empty() {
            return root;
        }
        root.child(
            div()
                .min_w_0()
                .pl(px(block.indent as f32 * 12.))
                .when(block.heading, |d| {
                    d.text_base().font_weight(FontWeight::BOLD)
                })
                .when(block.quote, |d| {
                    d.border_l_2()
                        .border_color(rgb(t.accent))
                        .pl_2()
                        .text_color(rgb(t.muted))
                })
                .when(block.code, |d| {
                    d.bg(rgb(t.bg))
                        .rounded_md()
                        .p_2()
                        .text_xs()
                        .font_family("Menlo")
                })
                .child(StyledText::new(block.text).with_highlights(block.spans)),
        )
    }
}
pub fn render(input: &str, t: Palette) -> Div {
    let mut root = div().flex().flex_col().gap_1().min_w_0();
    let mut block = Block::default();
    let mut lists = Vec::new();
    let (mut bold, mut italic, mut link, mut quote) = (false, false, false, false);
    for event in Parser::new(input) {
        match event {
            Event::Start(Tag::Heading { .. }) => block.heading = true,
            Event::Start(Tag::CodeBlock(_)) => block.code = true,
            Event::Start(Tag::BlockQuote(_)) => quote = true,
            Event::End(TagEnd::BlockQuote(_)) => quote = false,
            Event::Start(Tag::List(n)) => {
                root = block.flush(root, t);
                lists.push(n);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                block.indent = lists.len().saturating_sub(1);
                if let Some(Some(n)) = lists.last_mut() {
                    block.text = format!("{n}.  ");
                    *n += 1;
                } else {
                    block.text.push_str("•  ");
                }
            }
            Event::Start(Tag::Strong) => bold = true,
            Event::End(TagEnd::Strong) => bold = false,
            Event::Start(Tag::Emphasis) => italic = true,
            Event::End(TagEnd::Emphasis) => italic = false,
            Event::Start(Tag::Link { .. }) => link = true,
            Event::End(TagEnd::Link) => link = false,
            Event::HardBreak | Event::SoftBreak => block.text.push('\n'),
            Event::Rule => root = root.child(div().h(px(1.)).bg(rgb(t.line))),
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::Item,
            ) => root = block.flush(root, t),
            e => {
                let code = matches!(e, Event::Code(_));
                if let Event::Text(s) | Event::Code(s) | Event::Html(s) | Event::InlineHtml(s) = e {
                    block.quote = quote;
                    let start = block.text.len();
                    block.text.push_str(&s);
                    if bold || italic || link || code {
                        block.spans.push((
                            start..block.text.len(),
                            HighlightStyle {
                                font_weight: bold.then_some(FontWeight::BOLD),
                                font_style: italic.then_some(FontStyle::Italic),
                                color: (link || code).then(|| rgb(t.accent).into()),
                                background_color: code.then(|| rgb(t.bg).into()),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
        }
    }
    block.flush(root, t)
}
