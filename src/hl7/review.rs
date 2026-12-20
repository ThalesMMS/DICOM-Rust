pub mod input;
use super::charset::{decode_character_set, encode_character_set};
use super::parse::{
    raw_character_set, read_delimiters, split_outside_escapes, split_segment, valid_segment_name,
};
use super::{Delimiters, FieldExt, Message, ParseOptions};
use std::collections::BTreeMap;
pub const VERSIONS: [&str; 14] = [
    "2.1", "2.2", "2.3", "2.3.1", "2.4", "2.5", "2.5.1", "2.6", "2.7", "2.7.1", "2.8", "2.8.1",
    "2.8.2", "2.9",
];
#[derive(Clone)]
pub struct Options {
    pub bytes: usize,
    pub segments: usize,
    pub fields: usize,
    pub repeats: usize,
    pub depth: usize,
    pub skip_bad: bool,
    pub normalize: bool,
    pub encoding: Option<String>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            bytes: 16 << 20,
            segments: 10_000,
            fields: 1000,
            repeats: 1000,
            depth: 3,
            skip_bad: false,
            normalize: false,
            encoding: None,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Issue {
    Bytes,
    Segments,
    Fields,
    Repeats,
    Depth,
    Syntax,
    Fallback,
    Alias,
    Normalized,
    Version,
    Switch,
    Escape,
    Encoding,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub issue: Issue,
    pub line: usize,
    pub path: String,
}
fn finding(issue: Issue, line: usize, path: &str) -> Finding {
    Finding {
        issue,
        line,
        path: path.into(),
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub line: usize,
    pub length: usize,
}
pub struct Record {
    options: Options,
    encoding: String,
    decoded: Message,
    lines: Vec<String>,
    positions: Vec<usize>,
    trailing: bool,
    findings: Vec<Finding>,
    skipped: Vec<Skipped>,
}
const WINDOWS_HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
fn decode(charset: &str, payload: &[u8]) -> Option<String> {
    if charset.eq_ignore_ascii_case("windows-1252") {
        payload
            .iter()
            .map(|&b| {
                if (128..160).contains(&b) {
                    WINDOWS_HIGH.chars().nth((b - 128) as usize)
                } else {
                    Some(char::from(b))
                }
            })
            .collect()
    } else {
        decode_character_set(charset, payload).ok()
    }
}
fn encode(charset: &str, input: &str) -> Option<Vec<u8>> {
    if charset.eq_ignore_ascii_case("windows-1252") {
        input
            .chars()
            .map(|c| {
                if (c as u32) < 128 || (160..=255).contains(&(c as u32)) {
                    Some(c as u8)
                } else {
                    WINDOWS_HIGH
                        .chars()
                        .position(|x| x == c)
                        .map(|i| 128 + i as u8)
                }
            })
            .collect()
    } else {
        encode_character_set(charset, input).ok()
    }
}
fn valid_id(line: &[u8]) -> &str {
    std::str::from_utf8(line.get(..3).unwrap_or_default())
        .ok()
        .filter(|s| valid_segment_name(s))
        .unwrap_or_default()
}
pub fn parse(input: &[u8], options: &Options) -> Result<Record, Finding> {
    if input.len() > options.bytes {
        return Err(finding(Issue::Bytes, 0, ""));
    }
    let mut findings = Vec::new();
    let mut skipped = Vec::new();
    let mut rows = Vec::new();
    let mut begin = 0;
    let mut count = 0;
    let mut cursor = 0;
    while cursor < input.len() {
        let byte = input[cursor];
        cursor += 1;
        let terminal = matches!(byte, b'\r' | b'\n');
        if !terminal && cursor < input.len() {
            continue;
        }
        let line = count;
        count += 1;
        if count > options.segments {
            return Err(finding(Issue::Segments, line, ""));
        }
        let row = &input[begin..cursor - usize::from(terminal)];
        let pair = byte == b'\r' && input.get(cursor) == Some(&b'\n');
        if byte == b'\n' || pair {
            if !options.normalize {
                return Err(finding(Issue::Syntax, line, ""));
            }
            findings.push(finding(Issue::Normalized, line, ""));
            cursor += usize::from(pair);
        }
        begin = cursor;
        if row.is_empty() {
            continue;
        }
        let name = valid_id(row);
        if (rows.is_empty() && name != "MSH")
            || name.is_empty()
            || row.iter().any(|&x| x < 32 && x != 27)
        {
            if !options.skip_bad || name == "MSH" {
                return Err(finding(
                    Issue::Syntax,
                    line,
                    if rows.is_empty() { "MSH" } else { name },
                ));
            }
            skipped.push(Skipped {
                line,
                length: row.len(),
            });
            continue;
        }
        rows.push((line, row));
    }
    let &(line, header) = rows.first().ok_or_else(|| finding(Issue::Syntax, 0, ""))?;
    let d = read_delimiters(header).map_err(|_| finding(Issue::Syntax, line, "MSH"))?;
    let mut encoding = match &options.encoding {
        Some(value) => value.clone(),
        None => {
            raw_character_set(header, &d).map_err(|_| finding(Issue::Encoding, line, "MSH-18"))?
        }
    };
    if encoding == "UNICODE" {
        encoding = "UNICODE UTF-8".into();
        findings.push(finding(Issue::Alias, line, "MSH-18"));
    }
    if decode(&encoding, input)
        .and_then(|s| encode(&encoding, &s))
        .as_deref()
        != Some(input)
    {
        encoding = "8859/1".into();
        findings.push(finding(Issue::Fallback, line, "MSH-18"));
    }
    let mut record = Record {
        options: options.clone(),
        encoding,
        decoded: Message {
            delimiters: d,
            segments: Vec::new(),
        },
        lines: Vec::new(),
        positions: Vec::new(),
        trailing: matches!(input.last(), Some(b'\r' | b'\n')),
        findings,
        skipped,
    };
    let mut budget = 1_000_000usize;
    for (index, row) in rows {
        let name = valid_id(row);
        let text =
            decode(&record.encoding, row).ok_or_else(|| finding(Issue::Encoding, index, name))?;
        let first = record.lines.is_empty();
        if row.get(3) != Some(&d.field) || first != (name == "MSH") {
            if options.skip_bad && name != "MSH" {
                record.skipped.push(Skipped {
                    line: index,
                    length: row.len(),
                });
                continue;
            }
            return Err(finding(Issue::Syntax, index, name));
        }
        let cost = text
            .bytes()
            .filter(|b| [d.field, d.component, d.repetition, d.subcomponent].contains(b))
            .count();
        budget = budget
            .checked_sub(cost)
            .ok_or_else(|| finding(Issue::Bytes, index, ""))?;
        let opts = ParseOptions {
            max_fields: options.fields.min(i32::MAX as usize) as i64,
            max_repetitions: options.repeats.min(i32::MAX as usize) as i64,
            ..Default::default()
        };
        let segment = super::parse::parse_segment(&text, &d, &record.encoding, first, &opts)
            .map_err(|err| {
                if err.err.is(super::Sentinel::Limit) {
                    if err.field == 0 {
                        finding(Issue::Fields, index, name)
                    } else {
                        finding(Issue::Repeats, index, &format!("{name}-{}", err.field))
                    }
                } else {
                    finding(Issue::Syntax, index, name)
                }
            })?;
        if options.depth < 3 {
            for (fi, field) in segment
                .fields
                .iter()
                .enumerate()
                .skip(if first { 2 } else { 0 })
            {
                for repeat in field {
                    if options.depth < 2 && repeat.len() > 1 {
                        return Err(finding(
                            Issue::Depth,
                            index,
                            &format!("{name}-{}.1", fi + 1),
                        ));
                    }
                    if let Some(ci) = repeat.iter().position(|v| v.len() > 1) {
                        return Err(finding(
                            Issue::Depth,
                            index,
                            &format!("{name}-{}.{}.1", fi + 1, ci + 1),
                        ));
                    }
                }
            }
        }
        record.decoded.segments.push(segment);
        record.lines.push(text);
        record.positions.push(index);
    }
    if !VERSIONS.contains(&record.decoded.header().version.as_str()) {
        record
            .findings
            .push(finding(Issue::Version, line, "MSH-12"));
    }
    record.skipped.sort_unstable_by_key(|s| s.line);
    Ok(record)
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Absent,
    Empty,
    Null,
    Text(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct Path {
    name: String,
    occurrence: usize,
    field: usize,
    repeat: usize,
    component: usize,
    sub: usize,
}
fn positive(text: &str) -> Option<usize> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<usize>().ok().filter(|n| *n > 0)
}
fn bracket(text: &str) -> Option<(&str, usize)> {
    if let Some((start, number)) = text.split_once('[') {
        Some((start, positive(number.strip_suffix(']')?)?))
    } else {
        Some((text, 1))
    }
}
impl Path {
    pub fn parse(text: &str) -> Option<Self> {
        let (name, fields) = text.split_once('-')?;
        let (name, occurrence) = bracket(name)?;
        if !valid_segment_name(name) {
            return None;
        }
        let mut parts = fields.split('.');
        let (field, repeat) = bracket(parts.next()?)?;
        let (component, cr) = bracket(parts.next().unwrap_or("1"))?;
        let (sub, sr) = bracket(parts.next().unwrap_or("1"))?;
        if parts.next().is_some() || fields.matches('[').count() > 1 {
            return None;
        }
        Some(Self {
            name: name.into(),
            occurrence,
            field: positive(field)?,
            repeat: repeat.max(cr).max(sr),
            component: positive(component)?,
            sub: positive(sub)?,
        })
    }
    fn segment(&self, message: &Message) -> Option<usize> {
        message
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.name == self.name)
            .nth(self.occurrence - 1)
            .map(|(n, _)| n)
    }
}
impl std::fmt::Display for Path {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}[{}]-{}[{}].{}.{}",
            self.name, self.occurrence, self.field, self.repeat, self.component, self.sub
        )
    }
}
pub fn unescape(raw: &str, d: &Delimiters, encoding: &str) -> (String, Vec<Issue>) {
    let mut out = String::new();
    let mut notes = Vec::new();
    let mut rest = raw;
    let delim = char::from(d.escape);
    while let Some((prefix, tail)) = rest.split_once(delim) {
        out.push_str(prefix);
        let Some((sequence, tail)) = tail.split_once(delim) else {
            out.push(delim);
            out.push_str(tail);
            notes.push(Issue::Escape);
            return (out, notes);
        };
        rest = tail;
        let token = format!("{delim}{sequence}{delim}");
        let decoded = super::parse::unescape(&token, d, encoding);
        if matches!(sequence, "H" | "N") || sequence.starts_with(['Z', '.']) {
            out.push_str(&token);
        } else if sequence.starts_with(['C', 'M']) {
            out.push_str(&token);
            notes.push(Issue::Switch);
        } else if decoded == token {
            out.push_str(&token);
            notes.push(Issue::Escape);
        } else {
            out.push_str(&decoded);
        }
    }
    out.push_str(rest);
    (out, notes)
}
pub fn escape(value: &str, d: &Delimiters) -> String {
    use std::fmt::Write;
    let mark = char::from(d.escape);
    if value == super::NULL {
        return format!("{mark}X2222{mark}");
    }
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_control() {
            let _ = write!(out, "{mark}X{:02X}{mark}", ch as u32);
        } else if let Some((_, sub)) = [
            (d.field, 'F'),
            (d.component, 'S'),
            (d.repetition, 'R'),
            (d.subcomponent, 'T'),
            (d.escape, 'E'),
            (d.truncation, 'P'),
        ]
        .into_iter()
        .find(|(b, _)| char::from(*b) == ch)
        {
            out.extend([mark, sub, mark]);
        } else {
            out.push(ch);
        }
    }
    out
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Removed,
    Changed,
}
impl Record {
    pub fn message(&self) -> &Message {
        &self.decoded
    }
    pub fn encoding(&self) -> &str {
        &self.encoding
    }
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }
    pub fn positions(&self) -> &[usize] {
        &self.positions
    }
    pub fn wire(&self) -> Result<Vec<u8>, Finding> {
        let mut text = self.lines.join("\r");
        if self.trailing {
            text.push('\r');
        }
        encode(&self.encoding, &text).ok_or_else(|| finding(Issue::Encoding, 0, ""))
    }
    pub fn trimmed(&self) -> Result<Vec<u8>, super::Error> {
        self.decoded.marshal()
    }
    fn raw(&self, addr: &Path) -> Option<(usize, &str)> {
        let index = addr.segment(&self.decoded)?;
        let row = self.lines.get(index)?.as_bytes();
        let d = &self.decoded.delimiters;
        if index == 0 && addr.field == 1 {
            return Some((index, std::str::from_utf8(row.get(3..4)?).ok()?));
        }
        let fields = split_segment(row, d, index == 0, 1_000_001);
        let mut part = *fields.get(addr.field - usize::from(index == 0))?;
        if index != 0 || addr.field > 2 {
            for (delimiter, n) in [
                (d.repetition, addr.repeat),
                (d.component, addr.component),
                (d.subcomponent, addr.sub),
            ] {
                part = *split_outside_escapes(part, delimiter, d.escape, -1).get(n - 1)?;
            }
        }
        Some((index, std::str::from_utf8(part).ok()?))
    }
    pub fn value(&self, addr: &Path) -> Value {
        match self.raw(addr) {
            None => Value::Absent,
            Some((_, "")) => Value::Empty,
            Some((_, super::NULL)) => Value::Null,
            Some((_, raw)) => {
                Value::Text(unescape(raw, &self.decoded.delimiters, &self.encoding).0)
            }
        }
    }
    pub fn replace(&self, addr: &Path, value: Value, hex_fallback: bool) -> Result<Self, Finding> {
        let (index, raw) = self
            .raw(addr)
            .ok_or_else(|| finding(Issue::Syntax, 0, &addr.to_string()))?;
        let error = |issue| finding(issue, index, &addr.to_string());
        if index == 0 && matches!(addr.field, 1 | 2 | 18) {
            return Err(error(Issue::Syntax));
        }
        let d = &self.decoded.delimiters;
        if d.escape == 0 {
            return Err(error(Issue::Syntax));
        }
        let mut escaped = match value {
            Value::Absent => return Err(error(Issue::Syntax)),
            Value::Null => super::NULL.into(),
            Value::Empty => String::new(),
            Value::Text(text) => escape(&text, d),
        };
        if encode(&self.encoding, &escaped).is_none() {
            if !hex_fallback {
                return Err(error(Issue::Encoding));
            }
            let mut target = String::new();
            for ch in escaped.chars() {
                if encode(&self.encoding, &ch.to_string()).is_some() {
                    target.push(ch);
                } else {
                    target.push(char::from(d.escape));
                    target.push('X');
                    for b in ch.to_string().bytes() {
                        target.push_str(&format!("{b:02X}"));
                    }
                    target.push(char::from(d.escape));
                }
            }
            escaped = target;
        }
        let start = raw.as_ptr() as usize - self.lines[index].as_ptr() as usize;
        let mut rows = self.lines.clone();
        rows[index].replace_range(start..start + raw.len(), &escaped);
        let mut text = rows.join("\r");
        if self.trailing {
            text.push('\r');
        }
        let wire = encode(&self.encoding, &text).ok_or_else(|| error(Issue::Encoding))?;
        parse(&wire, &self.options)
    }
    fn leaves(&self) -> BTreeMap<Path, Value> {
        let mut result = BTreeMap::new();
        let mut counts = BTreeMap::new();
        let d = &self.decoded.delimiters;
        for (index, segment) in self.decoded.segments.iter().enumerate() {
            let count = counts.entry(&segment.name).or_insert(0usize);
            *count += 1;
            let fields = split_segment(self.lines[index].as_bytes(), d, index == 0, 1_000_001);
            for (f, field) in fields
                .iter()
                .enumerate()
                .skip(if index == 0 { 2 } else { 1 })
            {
                for (r, rep) in split_outside_escapes(field, d.repetition, d.escape, -1)
                    .iter()
                    .enumerate()
                {
                    for (c, component) in split_outside_escapes(rep, d.component, d.escape, -1)
                        .iter()
                        .enumerate()
                    {
                        for (s, leaf) in
                            split_outside_escapes(component, d.subcomponent, d.escape, -1)
                                .iter()
                                .enumerate()
                        {
                            let path = Path {
                                name: segment.name.clone(),
                                occurrence: *count,
                                field: f + usize::from(index == 0),
                                repeat: r + 1,
                                component: c + 1,
                                sub: s + 1,
                            };
                            let value = match *leaf {
                                b"" => Value::Empty,
                                b"\"\"" => Value::Null,
                                data => Value::Text(
                                    unescape(
                                        std::str::from_utf8(data).unwrap_or_default(),
                                        d,
                                        &self.encoding,
                                    )
                                    .0,
                                ),
                            };
                            result.insert(path, value);
                        }
                    }
                }
            }
        }
        result
    }
    pub fn changes(&self, other: &Self) -> BTreeMap<Path, Change> {
        let mut left = self.leaves();
        let mut diff = BTreeMap::new();
        for (path, value) in other.leaves() {
            let change = match left.remove(&path) {
                Some(old) if old == value => continue,
                Some(_) => Change::Changed,
                None => Change::Added,
            };
            diff.insert(path, change);
        }
        diff.extend(left.into_keys().map(|p| (p, Change::Removed)));
        diff
    }
    pub fn describe(&self, show_values: bool) -> String {
        use std::fmt::Write;
        let mut summary = String::new();
        for (path, value) in self.leaves() {
            if path.repeat == 1 && path.component == 1 && path.sub == 1 {
                let kind = match (path.name.as_str(), path.field) {
                    ("PID", 3) => "CX",
                    ("PID", 5) => "XPN",
                    ("PID", 11) => "XAD",
                    ("PID", 13) => "XTN",
                    ("OBX", 5) => {
                        let hint = path
                            .segment(&self.decoded)
                            .map(|i| self.decoded.segments[i].field(2).string())
                            .unwrap_or_default();
                        match hint {
                            "NM" | "CE" | "CWE" | "ST" | "TX" | "DT" | "TS" => hint,
                            _ => "unknown",
                        }
                    }
                    _ => "unknown",
                };
                let _ = writeln!(
                    summary,
                    "{}[{}]-{} type={kind}",
                    path.name, path.occurrence, path.field
                );
            }
            let (state, text) = match &value {
                Value::Text(s) => ("text", s.as_str()),
                Value::Null => ("null", ""),
                Value::Empty => ("empty", ""),
                Value::Absent => ("absent", ""),
            };
            let _ = write!(summary, "{path} length={} state={state}", text.len());
            if show_values {
                let _ = write!(summary, " {text:?}");
            }
            summary.push('\n');
        }
        summary
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
    Fraction,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp<'a> {
    pub raw: &'a str,
    pub precision: Precision,
    pub fraction: Option<&'a str>,
    pub offset: Option<i32>,
}
pub fn timestamp(raw: &str) -> Option<Timestamp<'_>> {
    if !raw.is_ascii() {
        return None;
    }
    let (main, offset) = if let Some(at) = raw.find(['-', '+']) {
        let zone = &raw[at + 1..];
        if zone.len() != 4 || !zone.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let h = zone[..2].parse::<i32>().ok()?;
        let m = zone[2..].parse::<i32>().ok()?;
        if h >= 24 || m >= 60 {
            return None;
        }
        let sign = if raw.as_bytes()[at] == b'-' { -1 } else { 1 };
        (&raw[..at], Some(sign * (h * 60 + m)))
    } else {
        (raw, None)
    };
    let (digits, fraction) = if let Some((whole, frac)) = main.split_once('.') {
        if whole.len() != 14
            || !(1..=4).contains(&frac.len())
            || !frac.bytes().all(|n| n.is_ascii_digit())
        {
            return None;
        }
        (whole, Some(frac))
    } else {
        (main, None)
    };
    let precision = match digits.len() {
        4 => Precision::Year,
        6 => Precision::Month,
        8 => Precision::Day,
        10 => Precision::Hour,
        12 => Precision::Minute,
        14 if fraction.is_some() => Precision::Fraction,
        14 => Precision::Second,
        _ => return None,
    };
    if !digits.bytes().all(|n| n.is_ascii_digit()) {
        return None;
    }
    let year = digits[..4].parse::<i32>().ok()?;
    if year == 0 {
        return None;
    }
    let part = |index: usize, default: u32| {
        digits
            .get(index..index + 2)
            .and_then(|s| s.parse().ok())
            .unwrap_or(default)
    };
    chrono::NaiveDate::from_ymd_opt(year, part(4, 1), part(6, 1))?.and_hms_opt(
        part(8, 0),
        part(10, 0),
        part(12, 0),
    )?;
    Some(Timestamp {
        raw,
        precision,
        fraction,
        offset,
    })
}
pub fn numeric(value: &str) -> bool {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    digits.bytes().any(|x| x.is_ascii_digit())
        && digits.bytes().all(|x| x.is_ascii_digit() || x == b'.')
        && digits.matches('.').count() <= 1
}
pub const PROFILE_VERSIONS: [&str; 5] = ["2.3.1", "2.4", "2.5", "2.5.1", "2.6"];
pub fn select_profile(version: &str) -> Option<(&'static str, bool)> {
    fn parse_id(s: &str) -> Option<[u16; 3]> {
        let mut it = s.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next()?.parse().ok()?;
        let patch = it.next().unwrap_or("0").parse().ok()?;
        it.next().is_none().then_some([major, minor, patch])
    }
    let id = parse_id(version)?;
    PROFILE_VERSIONS
        .into_iter()
        .rev()
        .find(|s| parse_id(s).is_some_and(|x| x <= id))
        .map(|s| (s, s != version))
}
pub fn components(version: &str, kind: &str) -> Option<usize> {
    let (version, _) = select_profile(version)?;
    Some(match kind {
        "FN" if version == "2.3.1" => 1,
        "FN" => 5,
        "CE" => 6,
        "CX" if version == "2.3.1" => 6,
        "CX" if version == "2.4" => 8,
        "CX" => 10,
        "CWE" if version != "2.3.1" => 9,
        "XPN" => 14,
        "XTN" => 12,
        "XAD" => 14,
        "SI" | "NM" | "DT" | "ST" => 1,
        _ => return None,
    })
}
pub struct Composite<'a> {
    fields: &'a super::Repetition,
}
impl<'a> Composite<'a> {
    pub fn get(&self, component: usize, part: usize) -> Option<&'a str> {
        Some(
            self.fields
                .get(component.checked_sub(1)?)?
                .get(part.checked_sub(1)?)?
                .as_str(),
        )
    }
    pub fn checked(
        fields: &'a super::Repetition,
        version: &str,
        expected: &str,
        actual: &str,
    ) -> Option<Self> {
        if fields.is_empty() || actual != expected || fields.len() > components(version, actual)? {
            return None;
        }
        let view = Self { fields };
        let first = view.get(1, 1).unwrap_or_default();
        if first == super::NULL {
            return None;
        }
        match actual {
            "CX" => {
                for index in [7, 8] {
                    if let Some(date) = view.get(index, 1).filter(|x| !x.is_empty()) {
                        if !matches!(date.len(), 4 | 6 | 8) {
                            return None;
                        }
                        timestamp(date)?;
                    }
                }
            }
            "SI" if first.is_empty() || !first.bytes().all(|c| c.is_ascii_digit()) => return None,
            "NM" if !numeric(first) => return None,
            "XTN" if version == "2.6" && !first.is_empty() => return None,
            _ => {}
        }
        Some(view)
    }
}
