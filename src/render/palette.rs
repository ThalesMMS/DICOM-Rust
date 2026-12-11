#![forbid(unsafe_code)]
use std::fmt;
pub const FORMAT: &str = "control-point-palette";
pub const VERSION: u32 = 1;
pub const MAX_POINTS: usize = 256;
pub const MAX_NAME_CHARS: usize = 64;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlPoint {
    pub position: f64,
    pub color: [u8; 3],
}
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub name: String,
    pub points: Vec<ControlPoint>,
}
#[derive(Debug, Clone, PartialEq)]
pub enum PaletteError {
    EmptyName,
    Name,
    TooFewPoints,
    TooManyPoints,
    Position(usize),
    Order(usize),
    Ends,
    Text(String),
    Format,
}
impl fmt::Display for PaletteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PaletteError::EmptyName => write!(f, "palette: empty name"),
            PaletteError::Name => write!(f, "palette: invalid name"),
            PaletteError::TooFewPoints => write!(f, "palette: fewer than two control points"),
            PaletteError::TooManyPoints => {
                write!(f, "palette: more than {MAX_POINTS} control points")
            }
            PaletteError::Position(i) => {
                write!(f, "palette: control point {i} is not between 0 and 1")
            }
            PaletteError::Order(i) => {
                write!(f, "palette: control point {i} lies before the previous one")
            }
            PaletteError::Ends => write!(f, "palette: the points must start at 0 and end at 1"),
            PaletteError::Text(e) => write!(f, "palette: {e}"),
            PaletteError::Format => write!(f, "palette: unknown format or version"),
        }
    }
}
impl std::error::Error for PaletteError {}
impl Palette {
    pub fn gray(name: &str) -> Palette {
        Palette {
            name: name.to_string(),
            points: vec![
                ControlPoint {
                    position: 0.0,
                    color: [0, 0, 0],
                },
                ControlPoint {
                    position: 1.0,
                    color: [255, 255, 255],
                },
            ],
        }
    }
    pub fn validate(&self) -> Result<(), PaletteError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(PaletteError::EmptyName);
        }
        if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
            return Err(PaletteError::Name);
        }
        if self.points.len() < 2 {
            return Err(PaletteError::TooFewPoints);
        }
        if self.points.len() > MAX_POINTS {
            return Err(PaletteError::TooManyPoints);
        }
        for (i, p) in self.points.iter().enumerate() {
            if !(p.position >= 0.0 && p.position <= 1.0) {
                return Err(PaletteError::Position(i));
            }
            if i > 0 && p.position < self.points[i - 1].position {
                return Err(PaletteError::Order(i));
            }
        }
        if self.points[0].position != 0.0 || self.points[self.points.len() - 1].position != 1.0 {
            return Err(PaletteError::Ends);
        }
        Ok(())
    }
    pub fn color_at(&self, value: f64) -> [u8; 3] {
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
            return [0, 0, 0];
        };
        let value = if value.is_nan() {
            0.0
        } else {
            value.clamp(0.0, 1.0)
        };
        if value <= first.position {
            let at_start = self
                .points
                .iter()
                .take_while(|p| p.position <= value)
                .last();
            return at_start.unwrap_or(first).color;
        }
        if value >= last.position {
            return last.color;
        }
        let right = self
            .points
            .iter()
            .position(|p| p.position > value)
            .unwrap_or(self.points.len() - 1);
        let (a, b) = (self.points[right - 1], self.points[right]);
        let span = b.position - a.position;
        if !(span > 0.0) {
            return b.color;
        }
        let t = (value - a.position) / span;
        let mix = |x: u8, y: u8| {
            (f64::from(x) + (f64::from(y) - f64::from(x)) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        [
            mix(a.color[0], b.color[0]),
            mix(a.color[1], b.color[1]),
            mix(a.color[2], b.color[2]),
        ]
    }
    pub fn table(&self) -> Vec<[u8; 3]> {
        (0..256)
            .map(|g| self.color_at(f64::from(g) / 255.0))
            .collect()
    }
    pub fn to_text(&self) -> String {
        let name: String = self
            .name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let mut out = format!("{FORMAT} {VERSION}\nname: {name}\n");
        for p in &self.points {
            let [r, g, b] = p.color;
            out.push_str(&format!("{} {r} {g} {b}\n", p.position));
        }
        out
    }
    pub fn from_text(text: &str) -> Result<Palette, PaletteError> {
        let bad = |what: &str, line: usize| PaletteError::Text(format!("line {line}: {what}"));
        let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim()));
        let (_, header) = lines.next().ok_or_else(|| bad("empty text", 1))?;
        let mut words = header.split_whitespace();
        if words.next() != Some(FORMAT) {
            return Err(PaletteError::Format);
        }
        if words.next().and_then(|v| v.parse::<u32>().ok()) != Some(VERSION)
            || words.next().is_some()
        {
            return Err(PaletteError::Format);
        }
        let (n, name) = lines.next().ok_or_else(|| bad("no name", 2))?;
        let name = name
            .strip_prefix("name:")
            .ok_or_else(|| bad("expected 'name:'", n))?
            .trim()
            .to_string();
        let mut points = Vec::new();
        for (n, line) in lines {
            if line.is_empty() {
                continue;
            }
            if points.len() >= MAX_POINTS {
                return Err(PaletteError::TooManyPoints);
            }
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [position, r, g, b] = fields.as_slice() else {
                return Err(bad("expected position, red, green, blue", n));
            };
            let position: f64 = position.parse().map_err(|_| bad("position", n))?;
            let channel = |s: &str| s.parse::<u8>().map_err(|_| bad("colour", n));
            points.push(ControlPoint {
                position,
                color: [channel(r)?, channel(g)?, channel(b)?],
            });
        }
        let palette = Palette { name, points };
        palette.validate()?;
        Ok(palette)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn point(position: f64, color: [u8; 3]) -> ControlPoint {
        ControlPoint { position, color }
    }
    fn hot() -> Palette {
        Palette {
            name: "Hot".into(),
            points: vec![
                point(0.0, [0, 0, 0]),
                point(0.5, [255, 0, 0]),
                point(1.0, [255, 255, 0]),
            ],
        }
    }
    #[test]
    fn colours_are_interpolated_between_the_points() {
        let p = hot();
        assert_eq!(p.validate(), Ok(()));
        assert_eq!(p.color_at(0.0), [0, 0, 0]);
        assert_eq!(p.color_at(0.25), [128, 0, 0]);
        assert_eq!(p.color_at(0.5), [255, 0, 0]);
        assert_eq!(p.color_at(0.75), [255, 128, 0]);
        assert_eq!(p.color_at(1.0), [255, 255, 0]);
        assert_eq!(p.color_at(-3.0), [0, 0, 0]);
        assert_eq!(p.color_at(7.0), [255, 255, 0]);
        assert_eq!(p.color_at(f64::NAN), [0, 0, 0]);
        let table = p.table();
        assert_eq!(table.len(), 256);
        assert_eq!((table[0], table[255]), ([0, 0, 0], [255, 255, 0]));
        assert_eq!(Palette::gray("g").table()[100], [100, 100, 100]);
    }
    #[test]
    fn two_points_on_one_position_make_a_step() {
        let p = Palette {
            name: "Step".into(),
            points: vec![
                point(0.0, [0, 0, 255]),
                point(0.5, [0, 0, 255]),
                point(0.5, [255, 0, 0]),
                point(1.0, [255, 0, 0]),
            ],
        };
        assert_eq!(p.validate(), Ok(()));
        assert_eq!(p.color_at(0.499), [0, 0, 255]);
        assert_eq!(p.color_at(0.5), [255, 0, 0]);
        assert_eq!(p.color_at(0.501), [255, 0, 0]);
    }
    #[test]
    fn invalid_tables_are_named() {
        let with = |f: &dyn Fn(&mut Palette)| {
            let mut p = hot();
            f(&mut p);
            p.validate()
        };
        assert_eq!(
            with(&|p| p.name = "  ".into()),
            Err(PaletteError::EmptyName)
        );
        assert_eq!(with(&|p| p.name = "a\nb".into()), Err(PaletteError::Name));
        assert_eq!(with(&|p| p.name = "x".repeat(65)), Err(PaletteError::Name));
        assert_eq!(
            with(&|p| p.points.truncate(1)),
            Err(PaletteError::TooFewPoints)
        );
        assert_eq!(
            with(&|p| p.points = vec![point(0.5, [0; 3]); 257]),
            Err(PaletteError::TooManyPoints)
        );
        assert_eq!(
            with(&|p| p.points[1].position = f64::NAN),
            Err(PaletteError::Position(1))
        );
        assert_eq!(
            with(&|p| p.points[1].position = 1.5),
            Err(PaletteError::Position(1))
        );
        assert_eq!(with(&|p| p.points.swap(1, 2)), Err(PaletteError::Order(2)));
        assert_eq!(
            with(&|p| p.points[0].position = 0.1),
            Err(PaletteError::Ends)
        );
    }
    #[test]
    fn the_text_form_round_trips_and_is_checked() {
        let mut p = hot();
        p.points[1].position = 1.0 / 3.0;
        let text = p.to_text();
        assert!(
            text.starts_with("control-point-palette 1\nname: Hot\n0 0 0 0\n"),
            "{text}"
        );
        assert_eq!(Palette::from_text(&text), Ok(p));
        let text = hot().to_text();
        assert!(matches!(Palette::from_text(""), Err(PaletteError::Text(_))));
        assert!(matches!(
            Palette::from_text(&text.replace("255 255 0", "255 256 0")),
            Err(PaletteError::Text(_))
        ));
        assert!(matches!(
            Palette::from_text(&text.replace("name:", "title:")),
            Err(PaletteError::Text(_))
        ));
        assert_eq!(
            Palette::from_text(&text.replace("palette 1", "palette 2")),
            Err(PaletteError::Format)
        );
        assert_eq!(
            Palette::from_text(&text.replace("control-point-palette", "other")),
            Err(PaletteError::Format)
        );
        assert_eq!(
            Palette::from_text(&text.replace("0.5 ", "5.0 ")),
            Err(PaletteError::Position(1))
        );
        assert_eq!(
            Palette::from_text(&format!("{text}{}", "1 0 0 0\n".repeat(300))),
            Err(PaletteError::TooManyPoints)
        );
    }
}
