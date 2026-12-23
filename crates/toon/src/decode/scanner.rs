#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLine<'a> {
    pub indent: usize,
    /// The whole line without its indentation and trailing spaces.
    pub body: &'a str,
    pub kind: LineKind<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineKind<'a> {
    Blank,
    KeyValue { key: &'a str, value: &'a str },
    KeyOnly { key: &'a str },
    ListItem { value: Option<&'a str> },
    Scalar(&'a str),
}

#[inline]
fn leading_spaces(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && b[i] == b' ' {
        i += 1;
    }
    i
}

#[inline]
#[cfg(feature = "perf_memchr")]
pub(crate) fn find_unquoted_colon(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut in_str = false;
    let mut escape = false;
    let mut i = 0usize;
    while i < b.len() {
        if in_str {
            if escape {
                escape = false;
                i += 1;
                continue;
            }
            if let Some(rel) = memchr::memchr2(b'"', b'\\', &b[i..]) {
                let idx = i + rel;
                match b[idx] {
                    b'\\' => {
                        escape = true;
                        i = idx + 1;
                    }
                    b'"' => {
                        in_str = false;
                        i = idx + 1;
                    }
                    _ => unreachable!(),
                }
                continue;
            } else {
                return None;
            }
        } else if let Some(rel) = memchr::memchr2(b'"', b':', &b[i..]) {
            let idx = i + rel;
            match b[idx] {
                b'"' => {
                    in_str = true;
                    i = idx + 1;
                }
                b':' => {
                    return Some(idx);
                }
                _ => unreachable!(),
            }
            continue;
        } else {
            return None;
        }
    }
    None
}

#[inline]
#[cfg(not(feature = "perf_memchr"))]
pub(crate) fn find_unquoted_colon(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut in_str = false;
    let mut escape = false;
    for (i, &ch) in b.iter().enumerate() {
        if in_str {
            if escape {
                escape = false;
                continue;
            }
            match ch {
                b'\\' => {
                    escape = true;
                }
                b'"' => {
                    in_str = false;
                }
                _ => {}
            }
        } else {
            match ch {
                b'"' => {
                    in_str = true;
                }
                b':' => {
                    return Some(i);
                }
                _ => {}
            }
        }
    }
    None
}

pub fn scan<'a>(input: &'a str) -> Vec<ParsedLine<'a>> {
    input
        .split_inclusive('\n')
        .map(|raw| {
            let line = raw.trim_end_matches('\n');
            let indent = leading_spaces(line);
            // A tab stays: it can delimit an empty last cell
            let body = line[indent..].trim_end_matches([' ', '\r']);
            ParsedLine {
                indent,
                body,
                kind: classify(body),
            }
        })
        .collect()
}

fn classify(body: &str) -> LineKind<'_> {
    if body.is_empty() {
        return LineKind::Blank;
    }
    if body == "-" {
        return LineKind::ListItem { value: None };
    }
    if let Some(rest) = body.strip_prefix("- ") {
        return LineKind::ListItem {
            value: Some(trim_ascii_start(rest)),
        };
    }
    if is_legacy_table_header(body) {
        return LineKind::Scalar(body);
    }
    let Some(colon) = find_unquoted_colon(body) else {
        return LineKind::Scalar(body);
    };
    let key = trim_ascii(&body[..colon]);
    let after = &body[colon + 1..];
    if trim_ascii(after).is_empty() {
        LineKind::KeyOnly { key }
    } else {
        LineKind::KeyValue {
            key,
            value: trim_ascii_start(after),
        }
    }
}

/// Whether `body` starts like a table header from before v3.0: `@` and a delimiter.
pub(crate) fn is_legacy_table_header(body: &str) -> bool {
    matches!(body.as_bytes(), [b'@', b',' | b'\t' | b'|', ..])
}

fn trim_ascii(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && matches!(bytes[start], b' ' | b'\t') {
        start += 1;
    }
    while end > start && matches!(bytes[end - 1], b' ' | b'\t') {
        end -= 1;
    }
    &s[start..end]
}

fn trim_ascii_start(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() && matches!(bytes[start], b' ' | b'\t') {
        start += 1;
    }
    &s[start..]
}
