use crate::decode::path_expand::QUOTED_DOT_MARKER;
use crate::decode::scanner::{
    LineKind, ParsedLine, find_unquoted_colon, is_legacy_table_header, scan,
};

#[cfg(not(feature = "std"))]
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use crate::number::has_forbidden_leading_zeros;
use crate::options::{ExpandPaths, Options};
use crate::value::{Number, Value};

pub struct Parser<'a> {
    lines: Vec<ParsedLine<'a>>,
    idx: usize,
    strict: bool,
    indent_size: usize,
    /// Whether `expand_paths` runs next and needs to tell quoted keys from dotted paths.
    mark_literal_keys: bool,
    error: Option<crate::error::Error>,
}

impl<'a> Parser<'a> {
    pub fn from_input(input: &'a str) -> Self {
        Self::from_lines(scan(input), false)
    }

    pub fn from_input_with_strict(input: &'a str, strict: bool) -> Self {
        Self::from_lines(scan(input), strict)
    }

    pub fn from_lines(lines: Vec<ParsedLine<'a>>, strict: bool) -> Self {
        Self {
            lines,
            idx: 0,
            strict,
            indent_size: 2,
            mark_literal_keys: false,
            error: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    fn skip_blanks(&mut self) {
        while let Some(line) = self.lines.get(self.idx) {
            if matches!(line.kind, LineKind::Blank) {
                self.idx += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<&ParsedLine<'a>> {
        self.lines.get(self.idx)
    }

    fn next(&mut self) -> Option<&ParsedLine<'a>> {
        let i = self.idx;
        self.idx += 1;
        self.lines.get(i)
    }

    /// The indentation of the next line with content, if that line is nested below `indent`.
    fn child_indent(&self, indent: usize) -> Option<usize> {
        self.lines[self.idx.min(self.lines.len())..]
            .iter()
            .find(|line| !matches!(line.kind, LineKind::Blank))
            .map(|line| line.indent)
            .filter(|&child| child > indent)
    }

    fn fail(&mut self, line: usize, message: String) {
        if self.error.is_none() {
            self.error = Some(crate::error::Error::Syntax { line, message });
        }
    }

    /// In strict mode, refuses blank lines between line index `start` and the current line.
    fn refuse_blanks_since(&mut self, start: usize, message: &str) {
        if !self.strict {
            return;
        }
        let blank = self.lines[start..self.idx]
            .iter()
            .position(|line| matches!(line.kind, LineKind::Blank));
        if let Some(offset) = blank {
            self.fail(start + offset + 1, message.to_string());
        }
    }

    fn parse_scalar_token(&mut self, s: &str) -> Value {
        self.parse_scalar_token_at_line(trim_ascii(s), self.idx)
    }

    fn parse_scalar_token_at_line(&mut self, s: &str, line_no: usize) -> Value {
        if s.starts_with('"') {
            match try_unescape_json_string(s) {
                Ok(st) => return Value::String(st),
                Err(e) if self.error.is_none() => {
                    self.error = Some(crate::error::Error::Syntax {
                        line: line_no,
                        message: e.message(),
                    });
                    // Return an empty string as a fallback
                    return Value::String(String::new());
                }
                Err(_) => return Value::String(String::new()),
            }
        }
        if has_forbidden_leading_zeros(s) {
            return Value::String(s.to_string());
        }
        match s {
            "true" => return Value::Bool(true),
            "false" => return Value::Bool(false),
            "null" => return Value::Null,
            _ => {}
        }
        // Fast path for pure integers (ASCII digits, optional leading '-')
        let bs = s.as_bytes();
        if !bs.is_empty() {
            if bs[0] == b'-' {
                if bs.len() > 1 && bs[1..].iter().all(|c| c.is_ascii_digit()) {
                    if let Ok(i) = s.parse::<i64>() {
                        return Value::Number(Number::I64(i));
                    }
                }
            } else if bs.iter().all(|c| c.is_ascii_digit()) {
                if let Ok(u) = s.parse::<u64>() {
                    return Value::Number(Number::U64(u));
                }
            }
        }
        match classify_numeric_hint(s) {
            Some(NumHint::Float) => {
                if let Ok(f) = s.parse::<f64>() {
                    if let Some(number) = number_from_f64(f) {
                        return Value::Number(number);
                    }
                }
            }
            Some(NumHint::IntSigned) => {
                if let Ok(i) = s.parse::<i64>() {
                    return Value::Number(Number::I64(i));
                }
                if let Some(number) = s.parse().ok().and_then(number_from_f64) {
                    return Value::Number(number);
                }
            }
            Some(NumHint::IntUnsigned) => {
                if let Ok(u) = s.parse::<u64>() {
                    return Value::Number(Number::U64(u));
                }
                if let Some(number) = s.parse().ok().and_then(number_from_f64) {
                    return Value::Number(number);
                }
            }
            None => {}
        }
        Value::String(s.to_string())
    }

    fn parse_key_token(&mut self, k: &str) -> String {
        self.parse_key_token_at_line(k, self.idx)
    }

    fn parse_key_token_at_line(&mut self, k: &str, line_no: usize) -> String {
        if !k.starts_with('"') {
            return self.mark_if_literal(k.to_string(), false);
        }
        match try_unescape_json_string(k) {
            Ok(key) => self.mark_if_literal(key, true),
            Err(e) => {
                self.fail(line_no, e.message());
                String::new()
            }
        }
    }

    /// Marks a key that `expand_paths` must keep whole. It takes one marker off again.
    fn mark_if_literal(&self, mut key: String, quoted: bool) -> String {
        let could_expand = quoted && key.contains('.');
        if self.mark_literal_keys && (could_expand || key.starts_with(QUOTED_DOT_MARKER)) {
            key.insert(0, QUOTED_DOT_MARKER);
        }
        key
    }

    fn parse_array(&mut self, indent: usize) -> Value {
        let mut arr = Vec::new();
        let mut previous_item = None;
        loop {
            self.skip_blanks();
            let value = match self.peek() {
                Some(line) if line.indent == indent => match line.kind {
                    LineKind::ListItem { value } => value,
                    _ => break,
                },
                _ => break,
            };
            if let Some(start) = previous_item {
                self.refuse_blanks_since(start, "blank line inside array");
            }
            previous_item = Some(self.idx);
            self.next();
            arr.push(match value {
                Some(value) => self.parse_list_item(value, indent),
                None => match self.child_indent(indent) {
                    Some(child_indent) => self.parse_node(child_indent),
                    None => Value::Object(Vec::new()),
                },
            });
        }
        Value::Array(arr)
    }

    /// Parses a list item from `text`, which follows a hyphen at `indent`.
    fn parse_list_item(&mut self, text: &str, indent: usize) -> Value {
        if let Some(header) = parse_array_header(text) {
            let key = header.key.as_ref().map(|key| self.parse_key_token(key));
            let value = self.parse_array_body(&header, indent);
            return match key {
                Some(key) => self.parse_list_item_object(key, value, indent),
                None => value,
            };
        }
        if let Some((key, value)) = split_kv_quote_aware(text) {
            let key = self.parse_key_token(key);
            let value = if value.is_empty() {
                // Anything at this object's own indentation is its next field, not a child
                self.parse_nested_value(indent + self.indent_size)
            } else {
                self.parse_scalar_token(value)
            };
            return self.parse_list_item_object(key, value, indent);
        }
        self.parse_scalar_token(text)
    }

    /// Adds the fields below the hyphen line to the one that is on it.
    fn parse_list_item_object(&mut self, key: String, value: Value, indent: usize) -> Value {
        let mut fields = Vec::new();
        fields.push((key, value));
        let mut field_indent = indent + self.indent_size;
        if !self.strict {
            field_indent = self.child_indent(indent).unwrap_or(field_indent);
        }
        if let Value::Object(mut rest) = self.parse_object(field_indent) {
            fields.append(&mut rest);
        }
        Value::Object(fields)
    }

    /// Parses what is nested below a `key:` line at `indent`; nothing means an empty object.
    fn parse_nested_value(&mut self, indent: usize) -> Value {
        match self.child_indent(indent) {
            Some(child_indent) => self.parse_node(child_indent),
            None => Value::Object(Vec::new()),
        }
    }

    fn parse_object(&mut self, indent: usize) -> Value {
        let mut map: Vec<(String, Value)> = Vec::new();
        loop {
            self.skip_blanks();
            // Support scalar keyed-array header lines like "key[N] v1,v2" by synthesizing a header
            if let Some(line) = self.peek() {
                if line.indent == indent {
                    if let LineKind::Scalar(s) = &line.kind {
                        if is_array_header_line(s) && s.contains('[') {
                            if let Some(header) = parse_scalar_keyed_array_header(s) {
                                if header.key.is_some() {
                                    self.next();
                                    let k = header
                                        .key
                                        .as_ref()
                                        .map(|k| self.parse_key_token(k))
                                        .unwrap_or_default();
                                    let v = self.parse_array_body(&header, indent);
                                    map.push((k, v));
                                    continue;
                                }
                            }
                        }
                    }
                }
            }

            let next_kind = if let Some(line) = self.peek() {
                if line.indent != indent {
                    break;
                }
                match &line.kind {
                    LineKind::KeyValue { key, value } => Some((Some(*key), Some(*value))),
                    LineKind::KeyOnly { key } => Some((Some(*key), None)),
                    _ => None,
                }
            } else {
                break;
            };
            let Some((key_opt, val_opt)) = next_kind else {
                break;
            };
            match (key_opt, val_opt) {
                (Some(kref), Some(vref)) => {
                    // Check if this is a keyed array header like "key[3]: 1,2,3"
                    if let Some(header) = parse_header_line(kref, vref) {
                        self.next();
                        let k = header
                            .key
                            .as_ref()
                            .map(|k| self.parse_key_token(k))
                            .unwrap_or_default();
                        let v = self.parse_array_body(&header, indent);
                        map.push((k, v));
                        continue;
                    }

                    self.next();
                    let k = self.parse_key_token(kref);
                    let v = self.parse_scalar_token(vref);
                    map.push((k, v));
                }
                (Some(kref), None) => {
                    // Check if this is an array header like "key[3]:" or "key[2]{id,name}:"
                    if let Some(header) = parse_header_line(kref, "") {
                        self.next();
                        let k = header
                            .key
                            .as_ref()
                            .map(|k| self.parse_key_token(k))
                            .unwrap_or_default();
                        let v = self.parse_array_body(&header, indent);
                        map.push((k, v));
                        continue;
                    }
                    self.next();
                    let k = self.parse_key_token(kref);
                    let Some(child_indent) = self.child_indent(indent) else {
                        map.push((k, Value::Object(Vec::new())));
                        continue;
                    };
                    self.skip_blanks();
                    let mut handled = false;
                    if let Some(nl) = self.peek() {
                        if nl.indent == child_indent && nl.indent > indent {
                            if let LineKind::Scalar(s0) = &nl.kind {
                                let header_text = *s0;
                                if let Some((dch, header_str)) = parse_header(header_text) {
                                    if self.strict && !(dch == ',' || dch == '\t' || dch == '|') {
                                        let line_no = self.idx + 1;
                                        self.error = Some(crate::error::Error::Syntax {
                                            line: line_no,
                                            message: format!(
                                                "invalid header delimiter '{}': expected ',', '\\t', or '|'",
                                                dch
                                            ),
                                        });
                                    }
                                    self.next();
                                    let raw_header_tokens = split_delim_aware(header_str, dch);
                                    let header_keys = raw_header_tokens
                                        .iter()
                                        .map(|h| self.parse_key_token(h))
                                        .collect::<Vec<_>>();
                                    if self.strict {
                                        if header_keys.is_empty() {
                                            let line_no = self.idx;
                                            self.error = Some(crate::error::Error::Syntax {
                                                line: line_no,
                                                message: "empty tabular header".to_string(),
                                            });
                                        }
                                        for &htok in raw_header_tokens.iter() {
                                            if !is_quoted_token(htok)
                                                && token_requires_quotes(htok, dch)
                                            {
                                                let line_no = self.idx;
                                                self.error = Some(crate::error::Error::Syntax {
                                                    line: line_no,
                                                    message: format!(
                                                        "unquoted header token requires quotes: {}",
                                                        htok
                                                    ),
                                                });
                                                break;
                                            }
                                        }
                                        for i in 0..header_keys.len() {
                                            for j in (i + 1)..header_keys.len() {
                                                if header_keys[i] == header_keys[j] {
                                                    let line_no = self.idx;
                                                    self.error =
                                                        Some(crate::error::Error::Syntax {
                                                            line: line_no,
                                                            message: format!(
                                                                "duplicate header key: {}",
                                                                header_keys[i]
                                                            ),
                                                        });
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                    let expected_cells = header_keys.len();
                                    let mut rows: Vec<Value> = Vec::new();
                                    loop {
                                        if self.strict {
                                            if let Some(bl) = self.peek() {
                                                if matches!(bl.kind, LineKind::Blank) {
                                                    let line_no = self.idx + 1;
                                                    self.error =
                                                        Some(crate::error::Error::Syntax {
                                                            line: line_no,
                                                            message: "blank line inside table"
                                                                .to_string(),
                                                        });
                                                }
                                            }
                                        }
                                        self.skip_blanks();
                                        let row_item: Option<&str> = if let Some(rowl) = self.peek()
                                        {
                                            if rowl.indent != child_indent {
                                                break;
                                            }
                                            match &rowl.kind {
                                                LineKind::ListItem { value: Some(rs) } => Some(*rs),
                                                _ => None,
                                            }
                                        } else {
                                            break;
                                        };
                                        let Some(rs) = row_item else {
                                            break;
                                        };
                                        let row_line = self.idx + 1;
                                        self.next();
                                        let row_trimmed = rs.trim_end();
                                        if self.strict
                                            && row_trimmed.as_bytes().last().copied()
                                                == Some(dch as u8)
                                        {
                                            self.error = Some(crate::error::Error::Syntax {
                                                line: row_line,
                                                message: "trailing delimiter in row".to_string(),
                                            });
                                        }
                                        let cells = split_delim_aware(rs, dch);
                                        if self.strict
                                            && self.error.is_none()
                                            && cells.len() != expected_cells
                                        {
                                            self.error = Some(crate::error::Error::Syntax {
                                                line: row_line,
                                                message: format!(
                                                    "row cell count {} does not match header {}",
                                                    cells.len(),
                                                    expected_cells
                                                ),
                                            });
                                        }
                                        if self.strict && self.error.is_none() {
                                            for ctok in &cells {
                                                if !is_quoted_token(ctok)
                                                    && cell_token_requires_quotes(ctok, dch)
                                                {
                                                    self.error =
                                                        Some(crate::error::Error::Syntax {
                                                            line: row_line,
                                                            message: format!(
                                                                "unquoted cell requires quotes: {}",
                                                                ctok
                                                            ),
                                                        });
                                                    break;
                                                }
                                            }
                                        }
                                        let mut om: Vec<(String, Value)> =
                                            Vec::with_capacity(expected_cells);
                                        for (i, hk) in header_keys.iter().enumerate() {
                                            let cell = cells.get(i).copied().unwrap_or("null");
                                            om.push((hk.clone(), self.parse_scalar_token(cell)));
                                        }
                                        rows.push(Value::Object(om));
                                    }
                                    if self.strict && rows.is_empty() {
                                        let line_no = self.idx;
                                        self.error = Some(crate::error::Error::Syntax {
                                            line: line_no,
                                            message: "empty table (no rows)".to_string(),
                                        });
                                    }
                                    map.push((k.clone(), Value::Array(rows)));
                                    handled = true;
                                }
                            }
                        }
                    }
                    if !handled {
                        // Check for bare scalar after key: - this is an error
                        // (scalars in object context must have a key)
                        if let Some(nl) = self.peek() {
                            if nl.indent > indent {
                                if let LineKind::Scalar(s) = &nl.kind {
                                    // Only error if it's a plain scalar, not a header line
                                    if !s.starts_with('@')
                                        && !s.starts_with('[')
                                        && self.error.is_none()
                                    {
                                        self.error = Some(crate::error::Error::Syntax {
                                            line: self.idx + 1,
                                            message: "missing colon in key-value context"
                                                .to_string(),
                                        });
                                    }
                                }
                            }
                        }
                        let v = self.parse_node(child_indent);
                        map.push((k, v));
                    }
                }
                _ => break,
            }
        }
        Value::Object(map)
    }

    fn parse_scalar_line(&mut self, indent: usize) -> Value {
        let s_opt = match self.peek() {
            Some(pl) => match &pl.kind {
                LineKind::Scalar(s) => Some(*s),
                _ => None,
            },
            None => None,
        };

        // Check if this is a tabular array header
        if let Some(s) = s_opt.filter(|s| is_legacy_table_header(s)) {
            if let Some((dch, header_str)) = parse_header(s) {
                // This is a tabular header, parse it as a root-level tabular array
                if self.strict && !(dch == ',' || dch == '\t' || dch == '|') {
                    let line_no = self.idx + 1;
                    self.error = Some(crate::error::Error::Syntax {
                        line: line_no,
                        message: format!(
                            "invalid header delimiter '{}': expected ',', '\\t', or '|'",
                            dch
                        ),
                    });
                }
                self.next(); // Consume the header line

                let raw_header_tokens = split_delim_aware(header_str, dch);
                let header_keys = raw_header_tokens
                    .iter()
                    .map(|h| self.parse_key_token(h))
                    .collect::<Vec<_>>();

                if self.strict {
                    if header_keys.is_empty() {
                        let line_no = self.idx;
                        self.error = Some(crate::error::Error::Syntax {
                            line: line_no,
                            message: "empty tabular header".to_string(),
                        });
                    }
                    for htok in raw_header_tokens.iter() {
                        if !is_quoted_token(htok) && token_requires_quotes(htok, dch) {
                            let line_no = self.idx;
                            self.error = Some(crate::error::Error::Syntax {
                                line: line_no,
                                message: format!("unquoted header token requires quotes: {}", htok),
                            });
                            break;
                        }
                    }
                    for i in 0..header_keys.len() {
                        for j in (i + 1)..header_keys.len() {
                            if header_keys[i] == header_keys[j] {
                                let line_no = self.idx;
                                self.error = Some(crate::error::Error::Syntax {
                                    line: line_no,
                                    message: format!("duplicate header key: {}", header_keys[i]),
                                });
                                break;
                            }
                        }
                    }
                }

                let expected_cells = header_keys.len();
                let mut rows: Vec<Value> = Vec::new();

                loop {
                    if self.strict {
                        if let Some(bl) = self.peek() {
                            if matches!(bl.kind, LineKind::Blank) {
                                let line_no = self.idx + 1;
                                self.error = Some(crate::error::Error::Syntax {
                                    line: line_no,
                                    message: "blank line inside table".to_string(),
                                });
                            }
                        }
                    }
                    self.skip_blanks();

                    let row_item: Option<&str> = if let Some(rowl) = self.peek() {
                        if rowl.indent != indent {
                            break;
                        }
                        match &rowl.kind {
                            LineKind::ListItem { value: Some(rs) } => Some(*rs),
                            _ => None,
                        }
                    } else {
                        break;
                    };

                    let Some(rs) = row_item else {
                        break;
                    };
                    let row_line = self.idx + 1;
                    self.next();

                    let row_trimmed = rs.trim_end();
                    if self.strict && row_trimmed.as_bytes().last().copied() == Some(dch as u8) {
                        self.error = Some(crate::error::Error::Syntax {
                            line: row_line,
                            message: "trailing delimiter in row".to_string(),
                        });
                    }

                    let cells = split_delim_aware(rs, dch);
                    if self.strict && self.error.is_none() && cells.len() != expected_cells {
                        self.error = Some(crate::error::Error::Syntax {
                            line: row_line,
                            message: format!(
                                "row cell count {} does not match header {}",
                                cells.len(),
                                expected_cells
                            ),
                        });
                    }
                    if self.strict && self.error.is_none() {
                        for ctok in &cells {
                            if !is_quoted_token(ctok) && cell_token_requires_quotes(ctok, dch) {
                                self.error = Some(crate::error::Error::Syntax {
                                    line: row_line,
                                    message: format!("unquoted cell requires quotes: {}", ctok),
                                });
                                break;
                            }
                        }
                    }

                    let mut om: Vec<(String, Value)> = Vec::with_capacity(expected_cells);
                    for (i, hk) in header_keys.iter().enumerate() {
                        let cell = cells.get(i).copied().unwrap_or("null");
                        om.push((hk.clone(), self.parse_scalar_token(cell)));
                    }
                    rows.push(Value::Object(om));
                }

                if self.strict && rows.is_empty() {
                    let line_no = self.idx;
                    self.error = Some(crate::error::Error::Syntax {
                        line: line_no,
                        message: "empty table (no rows)".to_string(),
                    });
                }

                return Value::Array(rows);
            }
        }

        // Not a tabular header, parse as regular scalar
        self.next();
        if let Some(s) = s_opt {
            return self.parse_scalar_token(s);
        }
        Value::Null
    }

    fn parse_node(&mut self, min_indent: usize) -> Value {
        self.skip_blanks();
        let Some(line) = self.peek() else {
            return Value::Null;
        };

        // Use actual line indent if it's at or past the minimum (supports non-multiple indentation)
        // Return Null if line is at lower indent than expected
        if line.indent < min_indent {
            return Value::Null;
        }
        let indent = line.indent;

        if line.body == "{0}:" {
            self.next();
            return Value::Object(Vec::new());
        }
        if let Some(header) = parse_array_header(line.body).filter(|h| h.key.is_none()) {
            self.next();
            return self.parse_array_body(&header, indent);
        }

        match &line.kind {
            LineKind::ListItem { .. } => self.parse_array(indent),
            LineKind::KeyValue { .. } | LineKind::KeyOnly { .. } => self.parse_object(indent),
            LineKind::Scalar(_) => self.parse_scalar_line(indent),
            _ => Value::Null,
        }
    }

    pub fn parse_document(&mut self) -> Value {
        self.skip_blanks();
        if self.peek().is_none() {
            // Empty document represents an empty object (root documents are implicitly objects)
            return Value::Object(Vec::new());
        }

        let indent = self.peek().unwrap().indent;
        let result = self.parse_node(indent);

        if self.strict {
            self.skip_blanks();
            if let Some(line) = self.peek() {
                let is_scalar = line.indent == indent && matches!(line.kind, LineKind::Scalar(_));
                let message = if is_scalar {
                    "two primitives at root depth in strict mode"
                } else {
                    "unexpected content after the end of the value"
                };
                self.fail(self.idx + 1, message.to_string());
            }
        }

        result
    }

    /// Parses the values, rows or items of an array whose header line is at `indent`.
    fn parse_array_body(&mut self, header: &ArrayHeader, indent: usize) -> Value {
        let header_line_no = self.idx; // Header was already consumed

        if self.strict && header.fields_delimiter_mismatch {
            self.fail(
                header_line_no,
                "mismatched delimiter between bracket and brace fields".to_string(),
            );
        }

        let child_indent = self
            .child_indent(indent)
            .unwrap_or(indent + self.indent_size);

        if let Some(ref fields) = header.fields {
            return self.parse_tabular_rows(header, fields, child_indent, header_line_no);
        }

        if let Some(inline) = header.inline_values.as_ref().filter(|v| !v.is_empty()) {
            let values = split_delim_aware(inline, header.delimiter);
            if values.len() != header.length {
                self.fail(
                    header_line_no,
                    format!(
                        "array length mismatch: header declares {} elements but found {}",
                        header.length,
                        values.len()
                    ),
                );
            }
            return Value::Array(
                values
                    .into_iter()
                    .map(|v| self.parse_scalar_token(v))
                    .collect(),
            );
        }

        self.parse_array_with_length_check(child_indent, header.length, header_line_no)
    }

    /// Parse tabular rows at the given indent level
    fn parse_tabular_rows(
        &mut self,
        header: &ArrayHeader,
        fields: &[String],
        row_indent: usize,
        header_line_no: usize,
    ) -> Value {
        let delimiter = header.delimiter;
        let header_keys: Vec<String> = fields.iter().map(|f| self.parse_key_token(f)).collect();
        let expected_cells = header_keys.len();

        let mut rows: Vec<Value> = Vec::new();
        let mut previous_row = None;

        loop {
            self.skip_blanks();
            let row_text = match self.peek() {
                Some(line) if line.indent == row_indent && is_table_row(line, delimiter) => {
                    line.body
                }
                _ => break,
            };
            if let Some(start) = previous_row {
                self.refuse_blanks_since(start, "blank line inside table");
            }
            previous_row = Some(self.idx);
            let row_line_no = self.idx + 1;
            self.next();

            let cells = split_delim_aware(row_text, delimiter);
            if cells.len() != expected_cells {
                let message = if self.strict && check_delimiter_mismatch(row_text, delimiter) {
                    "delimiter mismatch: row uses different delimiter than header declares"
                        .to_string()
                } else {
                    format!(
                        "tabular row has {} values but header declares {} fields",
                        cells.len(),
                        expected_cells
                    )
                };
                self.fail(row_line_no, message);
            }

            let mut om: Vec<(String, Value)> = Vec::with_capacity(header_keys.len());
            for (i, hk) in header_keys.iter().enumerate() {
                let cell = cells.get(i).copied().unwrap_or("");
                om.push((hk.clone(), self.parse_scalar_token(cell)));
            }
            rows.push(Value::Object(om));
        }

        if rows.len() != header.length {
            self.fail(
                header_line_no,
                format!(
                    "tabular array has {} rows but header declares {}",
                    rows.len(),
                    header.length
                ),
            );
        }

        Value::Array(rows)
    }

    /// Parse array with length validation
    fn parse_array_with_length_check(
        &mut self,
        indent: usize,
        expected_len: usize,
        header_line_no: usize,
    ) -> Value {
        let arr = self.parse_array(indent);
        if let Value::Array(ref items) = arr {
            if items.len() != expected_len && self.error.is_none() {
                self.error = Some(crate::error::Error::Syntax {
                    line: header_line_no,
                    message: format!(
                        "array length mismatch: header declares {} elements but found {}",
                        expected_len,
                        items.len()
                    ),
                });
            }
        }
        arr
    }
}

/// Legacy header parser for old @<delim> format (for backwards compatibility during transition)
fn parse_header(s: &str) -> Option<(char, &str)> {
    let mut it = s.chars();
    let at = it.next()?;
    if at != '@' {
        return None;
    }
    let dch = it.next()?;
    let rest = &s[2..];
    Some((dch, trim_ascii_start(rest)))
}

/// Parsed array header per spec v3.0
#[derive(Debug, Clone)]
pub struct ArrayHeader {
    pub key: Option<String>,             // Optional key prefix
    pub length: usize,                   // Declared length N
    pub delimiter: char,                 // Active delimiter (comma, tab, or pipe)
    pub fields: Option<Vec<String>>,     // Optional field names for tabular arrays
    pub inline_values: Option<String>,   // Optional inline values after colon
    pub fields_delimiter_mismatch: bool, // True if fields use a different delimiter than declared
}

/// Whether a line where a row can be is one, and not the next `key: value` (§9.3).
fn is_table_row(line: &ParsedLine, delimiter: char) -> bool {
    match line.kind {
        LineKind::Scalar(_) => true,
        LineKind::KeyValue { key, .. } | LineKind::KeyOnly { key } => {
            split_delim_aware(key, delimiter).len() > 1
        }
        LineKind::ListItem { .. } | LineKind::Blank => false,
    }
}

/// The number for `f`, as an integer where it is one, or `None` if it is out of range.
fn number_from_f64(f: f64) -> Option<Number> {
    const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;
    if !f.is_finite() {
        return None;
    }
    // `f % 1.0` because `f.fract()` needs std
    if f % 1.0 != 0.0 {
        return Some(Number::F64(f));
    }
    Some(if (0.0..2.0 * TWO_POW_63).contains(&f) {
        Number::U64(f as u64)
    } else if (-TWO_POW_63..0.0).contains(&f) {
        Number::I64(f as i64)
    } else {
        Number::F64(f)
    })
}

/// Parses the line `key: value` as an array header, if it is one.
fn parse_header_line(key: &str, value: &str) -> Option<ArrayHeader> {
    if !key.contains('[') {
        return None;
    }
    parse_array_header(&format!("{}: {}", key, value))
}

/// Parse a spec-compliant array header: key[N<delim?>]{fields}:[ values]
/// Returns None if not a valid array header
fn parse_array_header(s: &str) -> Option<ArrayHeader> {
    // Find the bracket that represents the array length, skipping any brackets inside quotes
    let bracket_start = find_unquoted_bracket(s)?;
    let bracket_end = find_matching_bracket(s, bracket_start)?;
    if find_unquoted_colon(s)? < bracket_start {
        return None; // The bracket is part of the value
    }

    // Key is everything before the bracket (may be empty for root arrays)
    let key_part = trim_ascii(&s[..bracket_start]);
    let key = if key_part.is_empty() {
        None
    } else {
        Some(key_part.to_string())
    };

    // Parse bracket content: N or N<delim>
    let bracket_content = &s[bracket_start + 1..bracket_end];
    let (length, delimiter) = parse_bracket_content(bracket_content)?;

    // After bracket, check for fields segment and colon
    let after_bracket = &s[bracket_end + 1..];
    let (fields, fields_delimiter_mismatch, rest_after_fields) = if after_bracket.starts_with('{') {
        // Parse fields segment
        let fields_end = find_matching_brace(after_bracket, 0)?;
        let fields_content = &after_bracket[1..fields_end];

        // Check for delimiter mismatch: if the declared delimiter is tab/pipe but
        // fields contain commas (and no declared delimiter), or vice versa
        let mismatch = check_delimiter_mismatch(fields_content, delimiter);

        let field_names: Vec<String> = split_delim_aware(fields_content, delimiter)
            .into_iter()
            .map(|s| s.to_string())
            .collect();
        let rest = &after_bracket[fields_end + 1..];
        (Some(field_names), mismatch, rest)
    } else {
        (None, false, after_bracket)
    };

    // Must have a colon
    if !rest_after_fields.starts_with(':') {
        return None;
    }

    // Inline values are everything after the colon (may be empty)
    let after_colon = &rest_after_fields[1..];
    let inline_values = if after_colon.is_empty() {
        None
    } else {
        Some(trim_ascii_start(after_colon).to_string())
    };

    Some(ArrayHeader {
        key,
        length,
        delimiter,
        fields,
        inline_values,
        fields_delimiter_mismatch,
    })
}

// Attempt to interpret a scalar line like "key[N]{fields}? values" as an array header with inline values
fn parse_scalar_keyed_array_header(s: &str) -> Option<ArrayHeader> {
    let bracket_start = find_unquoted_bracket(s)?;
    let bracket_end = find_matching_bracket(s, bracket_start)?;
    // Position after potential fields segment
    let mut pos = bracket_end + 1;
    if pos < s.len() && s.as_bytes()[pos] == b'{' {
        // fields segment present; find matching }
        let fields_end = find_matching_brace(s, pos)?;
        pos = fields_end + 1;
    }
    // Synthesize a colon after the bracket/fields segment
    let mut synthesized = String::with_capacity(s.len() + 1);
    synthesized.push_str(&s[..pos]);
    synthesized.push(':');
    synthesized.push_str(&s[pos..]);
    parse_array_header(&synthesized)
}

/// Check if a string uses a different delimiter than declared.
/// Returns true if there's evidence of using a different delimiter.
fn check_delimiter_mismatch(s: &str, declared: char) -> bool {
    // Count unquoted occurrences of each potential delimiter
    let bytes = s.as_bytes();
    let mut in_quote = false;
    let mut escape = false;
    let mut comma_count = 0usize;
    let mut tab_count = 0usize;
    let mut pipe_count = 0usize;

    for &b in bytes {
        if escape {
            escape = false;
            continue;
        }
        if in_quote {
            match b {
                b'\\' => escape = true,
                b'"' => in_quote = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_quote = true,
            b',' => comma_count += 1,
            b'\t' => tab_count += 1,
            b'|' => pipe_count += 1,
            _ => {}
        }
    }

    // If declared delimiter is comma, check if there's evidence of tab/pipe usage
    // If declared is tab/pipe, check if there's evidence of comma usage
    match declared {
        ',' => {
            // If tab or pipe appears and comma doesn't, it's a mismatch
            (tab_count > 0 || pipe_count > 0) && comma_count == 0
        }
        '\t' => {
            // If comma appears and tab doesn't, it's a mismatch
            comma_count > 0 && tab_count == 0
        }
        '|' => {
            // If comma or tab appears and pipe doesn't, it's a mismatch
            (comma_count > 0 || tab_count > 0) && pipe_count == 0
        }
        _ => false,
    }
}

/// Parse bracket content: "N" or "N<delim>" where delim is tab or pipe
fn parse_bracket_content(s: &str) -> Option<(usize, char)> {
    // Only trim leading/trailing spaces, NOT tabs (tabs are delimiters)
    let s = trim_spaces_only(s);
    if s.is_empty() {
        return None;
    }

    // Check for trailing delimiter symbol
    let last = s.chars().last()?;
    if last == '\t' || last == '|' {
        // Has explicit delimiter
        let num_part = &s[..s.len() - 1];
        let length = num_part.trim().parse::<usize>().ok()?;
        Some((length, last))
    } else {
        // No explicit delimiter means comma
        let length = s.parse::<usize>().ok()?;
        Some((length, ','))
    }
}

/// Trim only spaces, not tabs (since tabs can be delimiters)
fn trim_spaces_only(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && bytes[start] == b' ' {
        start += 1;
    }
    while end > start && bytes[end - 1] == b' ' {
        end -= 1;
    }
    &s[start..end]
}

/// Find the first '[' that's not inside quotes
fn find_unquoted_bracket(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_quote = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate() {
        if escape {
            escape = false;
            continue;
        }
        if in_quote {
            match b {
                b'\\' => escape = true,
                b'"' => in_quote = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_quote = true,
            b'[' => return Some(i),
            _ => {}
        }
    }
    None
}

/// Find the matching ] for a [ at the given position
fn find_matching_bracket(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if start >= bytes.len() || bytes[start] != b'[' {
        return None;
    }
    let mut depth = 0;
    for (i, &b) in bytes[start..].iter().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(start + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Find the matching } for a { at the given position  
fn find_matching_brace(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if start >= bytes.len() || bytes[start] != b'{' {
        return None;
    }
    let mut depth = 0;
    let mut in_quote = false;
    let mut escape = false;
    for (i, &b) in bytes[start..].iter().enumerate() {
        if escape {
            escape = false;
            continue;
        }
        if in_quote {
            match b {
                b'\\' => escape = true,
                b'"' => in_quote = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_quote = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(start + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Check if a line looks like an array header (has [N] pattern, not inside quotes)
fn is_array_header_line(s: &str) -> bool {
    // Find the first '[' that's not inside quotes
    let Some(bracket_start) = find_unquoted_bracket(s) else {
        return false;
    };
    let Some(bracket_end) = find_matching_bracket(s, bracket_start) else {
        return false;
    };
    let content = &s[bracket_start + 1..bracket_end];
    // Content should be digits optionally followed by delimiter
    let content = content.trim();
    if content.is_empty() {
        return false;
    }
    // Check if it starts with digits
    let first_non_digit = content.find(|c: char| !c.is_ascii_digit());
    match first_non_digit {
        None => content.parse::<usize>().is_ok(), // All digits
        Some(pos) => {
            // Must be digits followed by single delimiter char
            if pos == content.len() - 1 {
                let delim = content.chars().last().unwrap();
                return (delim == '\t' || delim == '|') && content[..pos].parse::<usize>().is_ok();
            }
            false
        }
    }
}

#[cfg(feature = "perf_memchr")]
fn split_delim_aware<'a>(s: &'a str, dch: char) -> Vec<&'a str> {
    let bytes = s.as_bytes();
    let delim = dch as u8;
    #[cfg(feature = "perf_smallvec")]
    let mut out: smallvec::SmallVec<[&'a str; 8]> = smallvec::SmallVec::new();
    #[cfg(not(feature = "perf_smallvec"))]
    let mut out: Vec<&'a str> = Vec::new();

    let mut in_str = false;
    let mut escape = false;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if in_str {
            // Inside quotes, only '"' and '\\' matter; delimiter is ignored.
            if escape {
                escape = false;
                i += 1;
                continue;
            }
            if let Some(rel) = memchr::memchr2(b'"', b'\\', &bytes[i..]) {
                let idx = i + rel;
                match bytes[idx] {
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
                break;
            }
        } else {
            // Outside quotes, any of '"' or delimiter are interesting.
            if let Some(rel) = memchr::memchr2(b'"', delim, &bytes[i..]) {
                let idx = i + rel;
                let b = bytes[idx];
                if b == b'"' {
                    in_str = true;
                    i = idx + 1;
                    continue;
                }
                // delimiter - preserve empty tokens for spec compliance
                let token = trim_ascii(&s[start..idx]);
                out.push(token);
                start = idx + 1;
                i = start;
                continue;
            } else {
                break;
            }
        }
    }
    if start <= bytes.len() {
        let token = trim_ascii(&s[start..]);
        out.push(token);
    }
    #[cfg(feature = "perf_smallvec")]
    {
        out.into_vec()
    }
    #[cfg(not(feature = "perf_smallvec"))]
    {
        out
    }
}

#[cfg(not(feature = "perf_memchr"))]
fn split_delim_aware<'a>(s: &'a str, dch: char) -> Vec<&'a str> {
    let bytes = s.as_bytes();
    #[cfg(feature = "perf_smallvec")]
    let mut out: smallvec::SmallVec<[&'a str; 8]> = smallvec::SmallVec::new();
    #[cfg(not(feature = "perf_smallvec"))]
    let mut out: Vec<&'a str> = Vec::new();
    let mut in_str = false;
    let mut escape = false;
    let mut start = 0usize;
    let delim = dch as u8;
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
                i += 1;
                continue;
            }
            match b {
                b'\\' => {
                    escape = true;
                }
                b'"' => {
                    in_str = false;
                }
                _ => {}
            }
            i += 1;
            continue;
        } else {
            if b == b'"' {
                in_str = true;
                i += 1;
                continue;
            }
            if b == delim {
                // Preserve empty tokens for spec compliance
                let token = trim_ascii(&s[start..i]);
                out.push(token);
                start = i + 1;
            }
            i += 1;
        }
    }
    if start <= len {
        let token = trim_ascii(&s[start..len]);
        out.push(token);
    }
    #[cfg(feature = "perf_smallvec")]
    {
        out.into_vec()
    }
    #[cfg(not(feature = "perf_smallvec"))]
    {
        out
    }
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

// Split a "key: value" pair in a single line, respecting quotes around the key and value
fn split_kv_quote_aware(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut in_str = false;
    let mut escape = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        } else {
            if b == b'"' {
                in_str = true;
                i += 1;
                continue;
            }
            if b == b':' {
                let key = trim_ascii(&s[..i]);
                let val = if i + 1 < s.len() {
                    trim_ascii_start(&s[i + 1..])
                } else {
                    ""
                };
                return Some((key, val));
            }
            i += 1;
        }
    }
    None
}

fn is_quoted_token(s: &str) -> bool {
    let t = trim_ascii(s);
    t.starts_with('"') && t.ends_with('"') && t.len() >= 2
}

fn token_requires_quotes(s: &str, dch: char) -> bool {
    use crate::options::Delimiter;
    let delim = match dch {
        ',' => Delimiter::Comma,
        '\t' => Delimiter::Tab,
        '|' => Delimiter::Pipe,
        _ => Delimiter::Comma,
    };
    crate::encode::primitives::needs_quotes(s, delim)
}

fn cell_token_requires_quotes(s: &str, dch: char) -> bool {
    // Stricter check for row cells that ignores numeric/boolean-like tokens,
    // focusing only on characters that would break parsing if left unquoted.
    if s.is_empty() {
        return true;
    }
    let t = trim_ascii(s);
    if t.is_empty() {
        return true;
    }
    // Delimiter presence would have split already for unquoted tokens, but keep for safety
    if t.contains(dch) {
        return true;
    }
    // Unquoted colon is ambiguous inside cells
    if t.contains(':') {
        return true;
    }
    // Dangerous characters requiring escaping in quoted strings
    if t.chars()
        .any(|c| c == '"' || c == '\\' || is_control_char(c))
    {
        return true;
    }
    // Leading/trailing spaces would be lost; enforce quoting
    if t.starts_with(' ') || t.ends_with(' ') {
        return true;
    }
    // A lone hyphen or strings starting with hyphen (non-numeric) can be ambiguous; require quotes
    if t == "-" {
        return true;
    }
    // If it starts with '-' but is not a valid number, require quotes
    if t.starts_with('-') && t.parse::<f64>().is_err() {
        return true;
    }
    // If it starts with '+', it's numeric-like and requires quotes for clarity
    if t.starts_with('+') {
        return true;
    }
    false
}

fn is_control_char(c: char) -> bool {
    let u = c as u32;
    u < 0x20 || u == 0x7F
}

pub fn parse_to_internal_value(input: &str) -> Value {
    let mut p = Parser::from_input(input);
    p.parse_document()
}

pub fn parse_to_internal_value_from_lines<'a>(
    lines: Vec<ParsedLine<'a>>,
    strict: bool,
) -> Result<Value, crate::error::Error> {
    parse_document_with(Parser::from_lines(lines, strict))
}

/// Parses `lines` for `options`. With path expansion on, the result must go to `expand_paths`.
pub(crate) fn parse_with_options(
    lines: Vec<ParsedLine<'_>>,
    options: &Options,
) -> Result<Value, crate::error::Error> {
    let mut p = Parser::from_lines(lines, options.strict);
    if options.indent > 0 {
        p.indent_size = options.indent;
    }
    p.mark_literal_keys = options.expand_paths == ExpandPaths::Safe;
    parse_document_with(p)
}

fn parse_document_with(mut p: Parser<'_>) -> Result<Value, crate::error::Error> {
    let v = p.parse_document();
    if let Some(err) = p.error {
        Err(err)
    } else {
        Ok(v)
    }
}

pub fn parse_to_value_with_strict(input: &str, strict: bool) -> Result<Value, crate::error::Error> {
    parse_document_with(Parser::from_input_with_strict(input, strict))
}

#[cfg(feature = "json")]
pub fn parse_to_value(input: &str) -> serde_json::Value {
    let v = parse_to_internal_value(input);
    to_json_value(v)
}

#[cfg(feature = "json")]
fn to_json_value(v: Value) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(b),
        Value::Number(n) => match n {
            Number::I64(i) => serde_json::Value::Number(i.into()),
            Number::U64(u) => serde_json::Value::Number(u.into()),
            Number::F64(f) => serde_json::Number::from_f64(f)
                .map(serde_json::Value::Number)
                .unwrap_or_else(|| serde_json::Value::String(f.to_string())),
        },
        Value::String(s) => serde_json::Value::String(s),
        Value::Array(a) => serde_json::Value::Array(a.into_iter().map(to_json_value).collect()),
        Value::Object(pairs) => {
            let mut m = serde_json::Map::new();
            for (k, vv) in pairs {
                m.insert(k, to_json_value(vv));
            }
            serde_json::Value::Object(m)
        }
    }
}

#[derive(Debug, Clone)]
enum StringParseError {
    Unterminated,
    InvalidEscape,
    TextAfterEnd,
}

impl StringParseError {
    fn message(&self) -> String {
        match self {
            StringParseError::Unterminated => "unterminated string",
            StringParseError::InvalidEscape => "invalid escape sequence",
            StringParseError::TextAfterEnd => "unexpected text after the closing quote",
        }
        .to_string()
    }
}

fn try_unescape_json_string(s: &str) -> Result<String, StringParseError> {
    // Check for proper termination: must start with " and end with "
    if !s.starts_with('"') {
        return Err(StringParseError::Unterminated);
    }
    if s.len() < 2 || !s.ends_with('"') {
        return Err(StringParseError::Unterminated);
    }
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                None => return Err(StringParseError::InvalidEscape),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some('b') => out.push('\u{0008}'),
                Some('f') => out.push('\u{000C}'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let mut code = 0u32;
                    for _ in 0..4 {
                        let d = chars.next().ok_or(StringParseError::InvalidEscape)?;
                        code = (code << 4) | hex_val(d).ok_or(StringParseError::InvalidEscape)?;
                    }
                    if let Some(c) = core::char::from_u32(code) {
                        out.push(c);
                    } else {
                        return Err(StringParseError::InvalidEscape);
                    }
                }
                Some(_) => return Err(StringParseError::InvalidEscape),
            }
        } else if ch == '"' {
            return Err(StringParseError::TextAfterEnd);
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

#[derive(Copy, Clone)]
enum NumHint {
    IntSigned,
    IntUnsigned,
    Float,
}

fn classify_numeric_hint(s: &str) -> Option<NumHint> {
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[0] == b'"' {
        return None;
    }
    let mut i = 0usize;
    if bytes[0] == b'-' || bytes[0] == b'+' {
        i = 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let mut has_dot = false;
    let mut has_exp = false;
    let mut in_exponent = false;
    for &b in &bytes[i..] {
        match b {
            b'0'..=b'9' => {
                // Digits are always valid
            }
            b'.' => {
                if in_exponent {
                    // Dots not allowed in exponent
                    return None;
                }
                has_dot = true;
            }
            b'e' | b'E' => {
                if has_exp {
                    // Multiple exponent markers not allowed
                    return None;
                }
                has_exp = true;
                in_exponent = true;
            }
            b'-' | b'+' => {
                if !in_exponent {
                    // Sign only allowed in exponent (already handled leading sign)
                    return None;
                }
                // Sign is valid right after 'e'/'E', mark that we've seen it
                in_exponent = false; // Don't allow multiple signs
            }
            _ => return None,
        }
    }
    if has_dot || has_exp {
        Some(NumHint::Float)
    } else if bytes[0] == b'-' {
        Some(NumHint::IntSigned)
    } else {
        Some(NumHint::IntUnsigned)
    }
}

fn hex_val(c: char) -> Option<u32> {
    match c {
        '0'..='9' => Some((c as u32) - ('0' as u32)),
        'a'..='f' => Some(10 + (c as u32) - ('a' as u32)),
        'A'..='F' => Some(10 + (c as u32) - ('A' as u32)),
        _ => None,
    }
}
