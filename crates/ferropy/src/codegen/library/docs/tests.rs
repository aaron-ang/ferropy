use indoc::indoc;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};

#[test]
fn explicit_languages_and_prose_stay_unchanged() {
    let source = indoc! {"
        See [str] and `inline` examples.

        ```rust
        assert_eq!(1 + 1, 2);
        ```

        ```console
        $ ferropy build app.py
        ```
    "};
    assert_eq!(super::python_blocks(source), source);
}

#[test]
fn python_examples_keep_their_text_and_container() {
    let source = indoc! {"
        See [str] for text.

        ```
        print('Ada')
        ```

            assert isinstance('Ada', str)

        > ```
        > print('Grace')
        > ```

        - Run:

              print('Lin')

        ```rust
        assert_eq!(1 + 1, 2);
        ```
    "};
    let output = super::python_blocks(source);
    let events = Parser::new(&output).collect::<Vec<_>>();
    let languages = events
        .iter()
        .filter_map(|event| match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language))) => {
                Some(language.as_ref())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(languages, ["python", "python", "python", "python", "rust"]);
    let text = events
        .iter()
        .filter_map(|event| match event {
            Event::Text(text) => Some(text.as_ref()),
            _ => None,
        })
        .collect::<String>();
    assert_eq!(
        text,
        "See [str] for text.print('Ada')\nassert isinstance('Ada', str)\nprint('Grace')\nRun:print('Lin')\nassert_eq!(1 + 1, 2);\n"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Start(Tag::BlockQuote(_))))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Start(Tag::List(None))))
    );
    assert!(output.starts_with("See [str] for text."));
}

#[test]
fn examples_preserve_tables_and_footnotes() {
    let source = indoc! {"
        See this[^note].

        ```
        print('Ada')
        ```

        A | B
        --|--
        a | b

        [^note]: Keep this note.
    "};
    let output = super::python_blocks(source);
    let events = Parser::new_ext(&output, super::OPTIONS).collect::<Vec<_>>();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Start(Tag::Table(_))))
    );
    assert!(
        events.iter().any(
            |event| matches!(event, Event::FootnoteReference(name) if name.as_ref() == "note")
        )
    );
    assert!(events.iter().any(
        |event| matches!(event, Event::Start(Tag::FootnoteDefinition(name)) if name.as_ref() == "note")
    ));
}
