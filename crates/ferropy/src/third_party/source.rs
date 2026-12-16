//! Read Python source as the interpreter does.

use ruff_python_ast::ModModule;
use ruff_python_parser::Parsed;

/// Parse the source of a module, or return None if the interpreter would
/// fail to import it too, as source that is not UTF-8 or does not parse.
///
/// # Errors
///
/// Returns the encoding the source declares if the interpreter would decode
/// it differently: one other than UTF-8, in source with bytes outside ASCII.
pub(super) fn parse(bytes: &[u8]) -> Result<Option<Parsed<ModModule>>, String> {
    let text = String::from_utf8_lossy(bytes);
    // CPython rejects a byte order mark beside any encoding but UTF-8.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if let Some(encoding) = encoding(text)
        && !is_utf8(&encoding)
        && !bytes.is_ascii()
    {
        return Err(encoding);
    }
    let Ok(source) = str::from_utf8(bytes) else {
        return Ok(None);
    };
    Ok(ruff_python_parser::parse_module(source).ok())
}

// The encoding a PEP 263 comment on one of the first two lines declares,
// as CPython's `^[ \t\f]*#.*?coding[:=][ \t]*([-\w.]+)` matches it in ASCII
// mode. The second line counts only if the first is blank or a comment.
fn encoding(source: &str) -> Option<String> {
    for line in source.lines().take(2) {
        let line = line.trim_start_matches([' ', '\t', '\x0c']);
        if line.is_empty() {
            continue;
        }
        let comment = line.strip_prefix('#')?;
        let name = comment.match_indices("coding").find_map(|(at, _)| {
            let rest = comment[at + "coding".len()..].strip_prefix([':', '='])?;
            let name: String = rest
                .trim_start_matches([' ', '\t'])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            (!name.is_empty()).then_some(name)
        });
        if name.is_some() {
            return name;
        }
    }
    None
}

// CPython's normalization of the names of UTF-8 in a coding comment.
fn is_utf8(encoding: &str) -> bool {
    let name = encoding.to_lowercase().replace('_', "-");
    name == "utf-8" || name.starts_with("utf-8-") || name == "utf8"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_only_source_cpython_decodes_differently() {
        let declared = |code: &[u8]| parse(code).err();
        let latin = Some("latin-1".to_owned());
        assert_eq!(declared("# coding: latin-1\nx = 'é'\n".as_bytes()), latin);
        assert_eq!(declared(b"# coding: latin-1\nx = '\xe9'\n"), latin);
        assert_eq!(declared("\n# coding: latin-1\nx = 'é'\n".as_bytes()), latin);
        // A byte order mark counts as non-ASCII.
        assert_eq!(declared("\u{feff}# coding: latin-1\n".as_bytes()), latin);
        assert_eq!(
            declared("x = 1\n# coding: latin-1\ny = 'é'\n".as_bytes()),
            None
        );
        assert_eq!(declared(b"# coding: latin-1\nx = 1\n"), None);
        assert_eq!(declared("# coding=UTF_8\nx = 'é'\n".as_bytes()), None);
        // CPython fails to import these too, with the same error.
        assert!(parse(b"x = '\xe9'\n").unwrap().is_none());
        assert!(parse(b"print 'x'\n").unwrap().is_none());
    }
}
