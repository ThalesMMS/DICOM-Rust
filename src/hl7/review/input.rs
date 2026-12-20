use super::{Finding, Issue, Options, Record, finding, parse};
use crate::hl7::{Segment, parse::read_header_delimiters};
use std::collections::VecDeque;
use std::ops::Range;
#[derive(Debug, PartialEq, Eq)]
pub struct Loss {
    pub index: usize,
    pub bytes: Range<usize>,
}
pub struct Batch<'a> {
    source: &'a [u8],
    pub batches: usize,
    pub messages: Vec<Record>,
    pub lost: Vec<Loss>,
}
fn is_envelope(row: &[u8]) -> bool {
    matches!(row.get(..3), Some(b"FHS" | b"BHS" | b"BTS" | b"FTS"))
}
fn count(row: &[u8], separator: u8) -> Option<usize> {
    if row.get(3) != Some(&separator) {
        return None;
    }
    let raw = row[4..].split(|&b| b == separator).next()?;
    if !raw.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(raw).ok()?.parse().ok()
}
impl<'a> Batch<'a> {
    pub fn wire(&self) -> &'a [u8] {
        self.source
    }
    pub fn open(bytes: &'a [u8], options: &Options, recover: bool) -> Result<Self, Finding> {
        if bytes.len() > 64 << 20 {
            return Err(finding(Issue::Bytes, 0, ""));
        }
        let mut result = Self {
            source: bytes,
            batches: 0,
            messages: vec![],
            lost: vec![],
        };
        let mut file = None;
        let mut batch = None;
        let mut terminal = false;
        let mut position = 0;
        let mut line = 0;
        let mut members = 0;
        let mut first = None;
        let mut strict = options.clone();
        strict.skip_bad = false;
        while position < bytes.len() {
            let start = position;
            let end = bytes[start..]
                .iter()
                .position(|b| matches!(b, b'\r' | b'\n'))
                .map_or(bytes.len(), |n| start + n);
            let row = &bytes[start..end];
            position = end;
            let err = || finding(Issue::Syntax, line, "");
            if bytes.get(position) == Some(&b'\r') {
                position += 1;
            }
            if bytes.get(position) == Some(&b'\n') {
                if !options.normalize {
                    return Err(err());
                }
                position += 1;
            }
            if terminal {
                return Err(err());
            }
            if row.starts_with(b"MSH") || is_envelope(row) {
                if let Some(begin) = first.take() {
                    let range = begin..start;
                    let index = result.messages.len() + result.lost.len();
                    match parse(&bytes[range.clone()], &strict) {
                        Ok(msg) => result.messages.push(msg),
                        Err(f) if recover && matches!(f.issue, Issue::Syntax | Issue::Encoding) => {
                            result.lost.push(Loss {
                                index,
                                bytes: range,
                            })
                        }
                        Err(f) => return Err(f),
                    }
                    members += 1;
                }
                match row.get(..3) {
                    Some(b"FHS") if line == 0 => {
                        file = Some(read_header_delimiters(row, "FHS").map_err(|_| err())?.field)
                    }
                    Some(b"BHS") if batch.is_none() => {
                        batch = Some(read_header_delimiters(row, "BHS").map_err(|_| err())?.field);
                        members = 0;
                    }
                    Some(b"MSH") if batch.is_some() => first = Some(start),
                    Some(b"BTS") if batch.and_then(|d| count(row, d)) == Some(members) => {
                        batch = None;
                        result.batches += 1;
                    }
                    Some(b"FTS")
                        if batch.is_none()
                            && file.and_then(|d| count(row, d)) == Some(result.batches) =>
                    {
                        file = None;
                        terminal = true;
                    }
                    _ => return Err(err()),
                }
            } else if first.is_none() {
                return Err(err());
            }
            line += 1;
            if line > 250_000 {
                return Err(finding(Issue::Segments, line, ""));
            }
        }
        if first.is_some() || file.is_some() || batch.is_some() || result.batches == 0 {
            return Err(finding(Issue::Syntax, line, ""));
        }
        Ok(result)
    }
}
pub fn join(members: &[&[u8]], file: bool) -> Result<Vec<u8>, Finding> {
    let mut out = Vec::new();
    if file {
        out.extend_from_slice(b"FHS|^~\\&\r");
    }
    out.extend_from_slice(b"BHS|^~\\&\r");
    for (index, &member) in members.iter().enumerate() {
        let msg = parse(member, &Options::default())?;
        if msg
            .decoded
            .segments
            .iter()
            .any(|s| is_envelope(s.name.as_bytes()))
        {
            return Err(finding(Issue::Syntax, index, ""));
        }
        if member.len().saturating_add(out.len()) > (64 << 20) - 128 {
            return Err(finding(Issue::Bytes, index, ""));
        }
        out.extend_from_slice(member);
        if !member.ends_with(b"\r") {
            out.push(b'\r');
        }
    }
    out.extend_from_slice(format!("BTS|{}\r", members.len()).as_bytes());
    if file {
        out.extend_from_slice(b"FTS|1\r");
    }
    Ok(out)
}
#[derive(Default)]
pub struct Stream {
    options: Options,
    body: Vec<u8>,
    row: Vec<u8>,
    lines: usize,
    after_cr: bool,
    ended: bool,
}
impl Stream {
    pub fn new(options: Options) -> Self {
        Self {
            options,
            ..Default::default()
        }
    }
    fn flush(&mut self, out: &mut Vec<Record>) -> Result<(), Finding> {
        if !self.body.is_empty() {
            out.push(parse(&self.body, &self.options)?);
            self.body.clear();
            self.lines = 0;
        }
        Ok(())
    }
    fn row_end(&mut self, terminated: bool) -> Result<(), Finding> {
        if !self.row.is_empty() && !is_envelope(&self.row) {
            self.lines += 1;
            if self.lines > self.options.segments {
                return Err(finding(Issue::Segments, self.lines - 1, ""));
            }
            self.body.extend_from_slice(&self.row);
            if terminated {
                self.body.push(b'\r');
            }
            if self.body.len() > self.options.bytes {
                return Err(finding(Issue::Bytes, 0, ""));
            }
        }
        self.row.clear();
        Ok(())
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Record>, Finding> {
        if self.ended {
            return Err(finding(Issue::Syntax, 0, ""));
        }
        let mut complete = Vec::new();
        for &byte in bytes {
            if byte == b'\n' && !self.options.normalize {
                return Err(finding(Issue::Syntax, self.lines, ""));
            }
            if byte == b'\n' && self.after_cr {
                self.after_cr = false;
                continue;
            }
            self.after_cr = byte == b'\r';
            if matches!(byte, b'\r' | b'\n') {
                self.row_end(true)?;
                continue;
            }
            self.row.push(byte);
            if self.row.len() == 3 && (self.row == b"MSH" || is_envelope(&self.row)) {
                self.flush(&mut complete)?;
            }
            if self.row.len() > self.options.bytes
                || (self.row.len() >= 3
                    && self.body.len().saturating_add(self.row.len()) > self.options.bytes)
            {
                return Err(finding(Issue::Bytes, 0, ""));
            }
        }
        Ok(complete)
    }
    pub fn finish(&mut self) -> Result<Vec<Record>, Finding> {
        self.ended = true;
        self.row_end(false)?;
        let mut out = Vec::new();
        self.flush(&mut out)?;
        Ok(out)
    }
    pub fn records(
        mut self,
        mut source: impl FnMut() -> Option<Vec<u8>>,
    ) -> impl Iterator<Item = Result<Record, Finding>> {
        let mut pending = VecDeque::new();
        std::iter::from_fn(move || {
            loop {
                if let Some(item) = pending.pop_front() {
                    return Some(Ok(item));
                }
                if self.ended {
                    return None;
                }
                let next = match source() {
                    Some(chunk) if chunk.len() > self.options.bytes => {
                        Err(finding(Issue::Bytes, 0, ""))
                    }
                    Some(chunk) => self.feed(&chunk),
                    None => self.finish(),
                };
                match next {
                    Ok(items) => pending.extend(items),
                    Err(e) => {
                        self.ended = true;
                        return Some(Err(e));
                    }
                }
            }
        })
    }
}
pub struct View<'a> {
    pub header: &'a [u8],
    pub row: &'a [u8],
    pub line: usize,
    pub options: &'a Options,
}
impl View<'_> {
    pub fn materialize(&self) -> Result<Segment, Finding> {
        let header = if self.line == 0 { &[][..] } else { self.header };
        if self.row.len().saturating_add(header.len()) > self.options.bytes {
            return Err(finding(Issue::Bytes, self.line, ""));
        }
        let mut opts = self.options.clone();
        opts.skip_bad = false;
        let mut parsed = parse(&[header, self.row].concat(), &opts).map_err(|mut f| {
            f.line = self.line;
            f
        })?;
        if parsed.decoded.segments.len() != if self.line == 0 { 1 } else { 2 } {
            return Err(finding(Issue::Syntax, self.line, ""));
        }
        parsed
            .decoded
            .segments
            .pop()
            .ok_or_else(|| finding(Issue::Syntax, self.line, ""))
    }
}
pub fn views<'a>(bytes: &'a [u8], options: &'a Options) -> impl Iterator<Item = View<'a>> {
    let header = bytes
        .split_inclusive(|&x| x == b'\r')
        .next()
        .unwrap_or_default();
    bytes
        .split_inclusive(|&x| x == b'\r')
        .enumerate()
        .map(move |(line, row)| View {
            header,
            row,
            line,
            options,
        })
}
