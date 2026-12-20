use super::Lut;
use crate::object::{Element, Object, Tag, Value, Vr};
const VOI: Tag = Tag::new(40, 0x3010);
const DESC: Tag = Tag::new(40, 0x3002);
const DATA: Tag = Tag::new(40, 0x3006);
const CENTER: Tag = Tag::new(40, 0x1050);
const WIDTH: Tag = Tag::new(40, 0x1051);
const FUNCTION: Tag = Tag::new(40, 0x1056);
const PHOTO: Tag = Tag::new(40, 4);
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Issue {
    Missing,
    Malformed,
    Empty,
    Short { expected: usize, actual: usize },
    Depth(u16),
    Length,
    Incompatible,
    Unavailable,
    NonStandard,
    Limit,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Status {
    Pass,
    Incomplete,
    Fail,
}
#[derive(Default)]
pub struct Choices {
    pub windows: Vec<(f64, f64)>,
    pub tables: Vec<(Lut, String)>,
    pub rejected: Vec<(usize, Issue)>,
}
impl Choices {
    pub fn preferred(&self) -> Option<Selection> {
        if !self.windows.is_empty() {
            Some(Selection::Window(0))
        } else {
            (!self.tables.is_empty()).then_some(Selection::Table(0))
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Selection {
    Window(usize),
    Table(usize),
}
fn word(s: &[u8], be: bool) -> u16 {
    if be {
        u16::from_be_bytes([s[0], s[1]])
    } else {
        u16::from_le_bytes([s[0], s[1]])
    }
}
struct Descriptor {
    count: usize,
    start: i64,
    bits: u16,
    signed: bool,
}
fn descriptor(elements: &[Element], be: bool) -> Result<Descriptor, Issue> {
    let el = elements
        .iter()
        .find(|e| e.tag() == DESC)
        .ok_or(Issue::Missing)?;
    let data = el.raw().filter(|d| d.len() == 6).ok_or(Issue::Malformed)?;
    let count = word(data, be) as usize;
    let start = word(&data[2..], be);
    let bits = word(&data[4..], be);
    let signed = el.vr() == Vr::SS;
    if !matches!(el.vr(), Vr::SS | Vr::US) {
        return Err(Issue::Malformed);
    }
    if !(8..=16).contains(&bits) {
        return Err(Issue::Depth(bits));
    }
    Ok(Descriptor {
        count: if count == 0 { 65536 } else { count },
        start: if signed {
            i64::from(start as i16)
        } else {
            i64::from(start)
        },
        bits,
        signed,
    })
}
fn payload(elements: &[Element]) -> Result<(Vr, &[u8]), Issue> {
    let el = elements
        .iter()
        .find(|e| e.tag() == DATA)
        .ok_or(Issue::Empty)?;
    Ok((
        el.vr(),
        el.raw().filter(|v| !v.is_empty()).ok_or(Issue::Empty)?,
    ))
}
fn budget(left: &mut usize, n: usize) -> Result<(), Issue> {
    *left = left.checked_sub(n).ok_or(Issue::Limit)?;
    Ok(())
}
fn read_lut(elements: &[Element], be: bool, left: &mut usize) -> Result<(Lut, String), Issue> {
    let d = descriptor(elements, be)?;
    let (vr, bytes) = payload(elements)?;
    let packed = vr == Vr::OW && d.bits == 8 && bytes.len() != 2 * d.count;
    let n = if packed { bytes.len() } else { bytes.len() / 2 };
    if n < d.count {
        return Err(Issue::Short {
            expected: d.count,
            actual: n,
        });
    }
    budget(left, d.count)?;
    let values = if packed {
        bytes[..d.count].iter().map(|&b| u16::from(b)).collect()
    } else {
        bytes[..d.count * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| word(b, be))
            .collect()
    };
    let lut = Lut::new(&[d.count as i64, d.start, i64::from(d.bits)], values)
        .map_err(|_| Issue::Malformed)?;
    let name = elements
        .iter()
        .find(|e| e.tag() == Tag::new(40, 0x3003))
        .and_then(|e| match &e.value {
            Value::Strings(s) => s.first().cloned(),
            Value::Raw(raw) if raw.len() <= 256 => {
                std::str::from_utf8(raw).ok().map(|s| s.trim().to_string())
            }
            _ => None,
        })
        .unwrap_or_default();
    Ok((lut, name))
}
fn items(obj: &Object) -> &[crate::object::DataSet] {
    match obj.get(VOI).map(|el| &el.value) {
        Some(Value::Sequence(seq)) => seq,
        _ => &[],
    }
}
pub fn choices(obj: &Object) -> Choices {
    let mut out = Choices::default();
    let mut left = 1 << 20;
    let f = obj.get_string(FUNCTION).unwrap_or_else(|| "LINEAR".into());
    if let (Ok(c), Ok(w)) = (obj.get_floats(CENTER), obj.get_floats(WIDTH)) {
        for pair in c.into_iter().zip(w).take(4096) {
            if pair.0.is_finite() && pair.1.is_finite() && width(&f, pair.1) == Ok(()) {
                out.windows.push(pair)
            }
        }
    }
    for (i, item) in items(obj).iter().enumerate() {
        if i >= 4096 {
            out.rejected.push((i, Issue::Limit));
            break;
        }
        match read_lut(&item.elements, obj.value_big_endian(), &mut left) {
            Ok(table) => out.tables.push(table),
            Err(e) => out.rejected.push((i, e)),
        }
    }
    out
}
fn width(f: &str, x: f64) -> Result<(), Issue> {
    match f {
        "LINEAR" if x >= 1. => Ok(()),
        "LINEAR_EXACT" | "SIGMOID" if x > 0. => Ok(()),
        "LINEAR" | "LINEAR_EXACT" | "SIGMOID" => Err(Issue::Malformed),
        _ => Err(Issue::NonStandard),
    }
}
fn decimal(s: &str) -> Result<f64, Issue> {
    if s.len() > 16 || s.contains(['\t', '\r', '\n']) {
        return Err(Issue::Unavailable);
    }
    let v = s
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or(Issue::Malformed)?;
    if v == 0.
        && s.split(['e', 'E'])
            .next()
            .unwrap_or_default()
            .contains(['1', '2', '3', '4', '5', '6', '7', '8', '9'])
    {
        return Err(Issue::Unavailable);
    }
    Ok(v)
}
pub fn applies(obj: &Object) -> bool {
    [VOI, CENTER, WIDTH, FUNCTION]
        .into_iter()
        .any(|tag| obj.has(tag))
}
pub fn validate(obj: &Object, mut evaluations: usize) -> (Status, Option<(Tag, Issue)>) {
    let result = validate_inner(obj, &mut evaluations);
    match result {
        Ok(()) => (Status::Pass, None),
        Err(e @ (_, Issue::Unavailable | Issue::Limit | Issue::NonStandard)) => {
            (Status::Incomplete, Some(e))
        }
        Err(e) => (Status::Fail, Some(e)),
    }
}
fn validate_inner(obj: &Object, left: &mut usize) -> Result<(), (Tag, Issue)> {
    if !applies(obj) {
        return Ok(());
    }
    budget(left, 1).map_err(|e| (VOI, e))?;
    if obj
        .get_string(PHOTO)
        .is_some_and(|p| !matches!(p.as_str(), "MONOCHROME1" | "MONOCHROME2"))
    {
        return Err((PHOTO, Issue::Incompatible));
    }
    if obj.has(CENTER) || obj.has(WIDTH) {
        let f = obj.get_string(FUNCTION).unwrap_or_else(|| "LINEAR".into());
        let mut n = 0;
        for tag in [CENTER, WIDTH] {
            let values = obj.get_strings(tag).ok_or((tag, Issue::Missing))?;
            budget(left, values.len()).map_err(|e| (tag, e))?;
            if tag == CENTER {
                n = values.len()
            } else if values.len() != n {
                return Err((tag, Issue::Length));
            }
            for s in &values {
                let value = decimal(s).map_err(|e| (tag, e))?;
                if tag == WIDTH {
                    width(&f, value).map_err(|e| (tag, e))?;
                }
            }
        }
    }
    let be = obj.value_big_endian();
    if obj.has(VOI) && items(obj).is_empty() {
        return Err((VOI, Issue::Missing));
    }
    for item in items(obj) {
        let d = descriptor(&item.elements, be).map_err(|e| (DESC, e))?;
        budget(left, d.count).map_err(|e| (DESC, e))?;
        if !matches!(d.bits, 8 | 16) {
            return Err((DESC, Issue::Depth(d.bits)));
        }
        let mut signed = obj
            .get_int(Tag::new(40, 0x103))
            .map_err(|_| (DESC, Issue::Unavailable))?
            == 1;
        for tag in [Tag::new(40, 0x1052), Tag::new(40, 0x1053)] {
            if let Some(e) = obj.get(tag) {
                let s = match &e.value {
                    Value::Strings(v) => v.first().map(String::as_str),
                    Value::Raw(v) => std::str::from_utf8(v).ok(),
                    _ => None,
                };
                let value = decimal(s.ok_or((DESC, Issue::Unavailable))?)
                    .map_err(|_| (DESC, Issue::Unavailable))?;
                signed |= value < 0.;
            }
        }
        if signed != d.signed {
            return Err((DESC, Issue::Incompatible));
        }
        let (vr, raw) = payload(&item.elements).map_err(|e| (DATA, e))?;
        if d.bits == 8 && (be || vr != Vr::OW || raw.len() == 2 * d.count && d.count != 1) {
            return Err((DATA, Issue::NonStandard));
        }
        let expected = if d.bits == 8 {
            d.count.next_multiple_of(2)
        } else {
            2 * d.count
        };
        if raw.len() != expected {
            return Err((DATA, Issue::Length));
        }
    }
    Ok(())
}
