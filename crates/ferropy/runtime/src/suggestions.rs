//! The close-match search behind `CPython`'s "Did you mean" hints, ported
//! from `Python/suggestions.c` and the pure-Python copy in `traceback.py`.

const MAX_CANDIDATE_ITEMS: usize = 750;
const MAX_STRING_SIZE: usize = 40;
const MOVE_COST: usize = 2;
const CASE_COST: usize = 1;

fn byte_cost(a: u8, b: u8) -> usize {
    if a & 31 != b & 31 {
        MOVE_COST
    } else if a == b {
        0
    } else if a.eq_ignore_ascii_case(&b) {
        CASE_COST
    } else {
        MOVE_COST
    }
}

// `traceback._substitution_cost`, which compares code points.
fn char_cost(a: char, b: char) -> usize {
    if a == b {
        0
    } else if a.to_lowercase().eq(b.to_lowercase()) {
        CASE_COST
    } else {
        MOVE_COST
    }
}

// The edit distance between two strings, as bytes or code points, or
// `max_cost + 1` once it exceeds `max_cost`.
fn levenshtein_distance<T: Copy + Eq>(
    a: &[T],
    b: &[T],
    max_cost: usize,
    substitution_cost: fn(T, T) -> usize,
) -> usize {
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[prefix..], &b[prefix..]);
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a, b) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    if a.is_empty() || b.is_empty() {
        return (a.len() + b.len()) * MOVE_COST;
    }
    if a.len() > MAX_STRING_SIZE || b.len() > MAX_STRING_SIZE {
        return max_cost + 1;
    }
    let (a, b) = if b.len() < a.len() { (b, a) } else { (a, b) };
    if (b.len() - a.len()) * MOVE_COST > max_cost {
        return max_cost + 1;
    }
    // One row of the distance matrix, updated in place.
    let mut row: Vec<usize> = (1..=a.len()).map(|index| index * MOVE_COST).collect();
    let mut result = 0;
    for (b_index, &code) in b.iter().enumerate() {
        let mut distance = b_index * MOVE_COST;
        result = distance;
        let mut minimum = usize::MAX;
        for (cell, &item) in row.iter_mut().zip(a) {
            let substitute = distance + substitution_cost(code, item);
            distance = *cell;
            let insert_delete = result.min(distance) + MOVE_COST;
            result = insert_delete.min(substitute);
            *cell = result;
            minimum = minimum.min(result);
        }
        if minimum > max_cost {
            return max_cost + 1;
        }
    }
    result
}

/// The candidate closest to `name`, if one is close enough, as
/// `_Py_CalculateSuggestions` chooses it.
pub(crate) fn closest<'a>(name: &str, candidates: &[&'a str]) -> Option<&'a str> {
    if candidates.len() >= MAX_CANDIDATE_ITEMS {
        return None;
    }
    let mut suggestion: Option<(&str, usize)> = None;
    for &item in candidates {
        if item == name {
            continue;
        }
        // No more than a third of the characters involved may change.
        let mut max_distance = (name.len() + item.len() + 3) * MOVE_COST / 6;
        if let Some((_, distance)) = suggestion {
            max_distance = max_distance.min(distance - 1);
        }
        let distance =
            levenshtein_distance(name.as_bytes(), item.as_bytes(), max_distance, byte_cost);
        if distance <= max_distance {
            suggestion = Some((item, distance));
        }
    }
    suggestion.map(|(item, _)| item)
}

/// The candidate closest to `name` by code points, as the pure-Python
/// search in `traceback.py` chooses it.
pub(crate) fn closest_by_char<'a>(name: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let name: Vec<char> = name.chars().collect();
    if candidates.len() > MAX_CANDIDATE_ITEMS || name.len() > MAX_STRING_SIZE {
        return None;
    }
    let mut best = name.len();
    let mut suggestion = None;
    for &item in candidates {
        let chars: Vec<char> = item.chars().collect();
        if chars == name {
            continue;
        }
        let max_distance =
            ((chars.len() + name.len() + 3) * MOVE_COST / 6).min(best.saturating_sub(1));
        let distance = levenshtein_distance(&name, &chars, max_distance, char_cost);
        if distance <= max_distance {
            suggestion = Some(item);
            best = distance;
        }
    }
    suggestion
}

#[cfg(test)]
mod tests;
