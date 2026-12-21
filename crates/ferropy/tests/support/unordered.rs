//! Set displays in program output, which Python prints in no fixed order.

/// Sort the elements of every set display in `text`, inside other displays
/// too, so outputs that differ only in set order compare equal. Dict
/// displays keep their order, which Python guarantees.
pub fn unordered(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        if let Some((display, len)) = display(&rest[open..]) {
            out.push_str(&display.text);
            rest = &rest[open + len..];
        } else {
            out.push('{');
            rest = &rest[open + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// Report whether `text` holds a set display of more than one element,
/// whose order varies.
pub fn has_set(text: &str) -> bool {
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        match display(&rest[open..]) {
            Some((display, _)) if display.set => return true,
            Some((_, len)) => rest = &rest[open + len..],
            None => rest = &rest[open + 1..],
        }
    }
    false
}

struct Display {
    text: String,
    // Whether this display or one inside it is a set of more than one
    // element.
    set: bool,
}

// Parse the display that `text` starts with, returning it with its elements
// sorted if it is a set, and its length in `text`. Text that is not a
// display, such as an unmatched brace, yields `None`.
fn display(text: &str) -> Option<(Display, usize)> {
    let close = matching(text)?;
    let inner = &text[1..close];
    let items = split(inner);
    let dict = inner.is_empty() || items.iter().any(|item| top_level(item, ": "));
    let mut set = !dict && items.len() > 1;
    let mut parts: Vec<String> = items
        .into_iter()
        .map(|item| {
            set |= has_set(item);
            unordered(item)
        })
        .collect();
    if !dict {
        parts.sort();
    }
    let text = format!("{{{}}}", parts.join(", "));
    Some((Display { text, set }, close + 1))
}

// The index of the brace that closes the one `text` starts with.
fn matching(text: &str) -> Option<usize> {
    let (i, c, _) = unquoted(text).find(|&(_, c, depth)| depth == 1 && ")]}".contains(c))?;
    (c == '}').then_some(i)
}

// Split a display's contents at its top-level `", "` separators.
fn split(inner: &str) -> Vec<&str> {
    if inner.is_empty() {
        return Vec::new();
    }
    let mut items = Vec::new();
    let mut start = 0;
    for (i, c, depth) in unquoted(inner) {
        if c == ',' && depth == 0 && inner[i..].starts_with(", ") {
            items.push(&inner[start..i]);
            start = i + 2;
        }
    }
    items.push(&inner[start..]);
    items
}

// Report whether `item` holds `pattern` outside any nested display or string.
fn top_level(item: &str, pattern: &str) -> bool {
    unquoted(item).any(|(i, _, depth)| depth == 0 && item[i..].starts_with(pattern))
}

// The characters of `text` outside the strings that reprs quote, each with
// its index and the bracket depth before it.
fn unquoted(text: &str) -> impl Iterator<Item = (usize, char, usize)> + '_ {
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    text.char_indices().filter_map(move |(i, c)| {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            return None;
        }
        let before = depth;
        match c {
            '\'' | '"' => {
                quote = Some(c);
                return None;
            }
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        Some((i, c, before))
    })
}
