use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use pulldown_cmark_to_cmark as cmark;

const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS);

pub(super) fn python_blocks(documentation: &str) -> String {
    let mut changed = false;
    let events = Parser::new_ext(documentation, OPTIONS)
        .into_offset_iter()
        .map(|(mut event, range)| {
            if let Event::Start(Tag::CodeBlock(kind)) = &mut event
                && match kind {
                    CodeBlockKind::Indented => true,
                    CodeBlockKind::Fenced(info) => info.trim().is_empty(),
                }
            {
                *kind = CodeBlockKind::Fenced("python".into());
                changed = true;
                (event, None)
            } else {
                (event, Some(range))
            }
        })
        .collect::<Vec<_>>();
    if !changed {
        return documentation.to_owned();
    }
    let mut output = String::new();
    cmark::cmark_with_source_range(events, documentation, &mut output, OPTIONS)
        .expect("parser events with explicit code languages remain valid Markdown");
    output
}

#[cfg(test)]
mod tests;
