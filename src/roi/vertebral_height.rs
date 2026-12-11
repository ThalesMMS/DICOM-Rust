#![allow(clippy::neg_cmp_op_on_partial_ord)]
use super::Error;
pub const ERR_VERTEBRAL_BODY_MASK: &str = "roi: vertebral body mask cannot be measured";
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VertebralLevel(u8);
impl VertebralLevel {
    pub const T4: VertebralLevel = VertebralLevel(10);
    pub const L5: VertebralLevel = VertebralLevel(23);
    pub const LAST: VertebralLevel = VertebralLevel(24);
    pub fn from_index(index: i64) -> Option<VertebralLevel> {
        (0..=i64::from(Self::LAST.0))
            .contains(&index)
            .then_some(VertebralLevel(index as u8))
    }
    pub fn index(self) -> i64 {
        i64::from(self.0)
    }
    pub fn parse(name: &str) -> Option<VertebralLevel> {
        let name = name.trim();
        let mut chars = name.chars();
        let region = chars.next()?.to_ascii_uppercase();
        let number: i64 = chars.as_str().parse().ok()?;
        let (first, count) = match region {
            'C' => (0, 7),
            'T' => (7, 12),
            'L' => (19, 6),
            _ => return None,
        };
        (1..=count)
            .contains(&number)
            .then(|| VertebralLevel((first + number - 1) as u8))
    }
    pub fn name(self) -> String {
        match self.0 {
            0..=6 => format!("C{}", self.0 + 1),
            7..=18 => format!("T{}", self.0 - 6),
            _ => format!("L{}", self.0 - 18),
        }
    }
    pub fn shifted(self, by: i64) -> Option<VertebralLevel> {
        Self::from_index(self.index() + by)
    }
    pub fn gradable(self) -> bool {
        self >= Self::T4 && self <= Self::L5
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heights {
    pub anterior_mm: f64,
    pub middle_mm: f64,
    pub posterior_mm: f64,
}
impl Heights {
    pub fn valid(&self) -> bool {
        [self.anterior_mm, self.middle_mm, self.posterior_mm]
            .iter()
            .all(|h| h.is_finite() && *h > 0.0)
    }
    fn tallest_margin(&self) -> f64 {
        self.anterior_mm.max(self.posterior_mm)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Deformity {
    Wedge,
    Biconcave,
    Crush,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ungraded {
    OutOfRange,
    Truncated,
    Doubtful,
    NotMeasured,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertebra {
    pub level: VertebralLevel,
    pub heights: Option<Heights>,
    pub truncated: bool,
    pub doubtful: bool,
}
impl Vertebra {
    fn reference_height(&self) -> Option<f64> {
        let heights = self.heights.filter(Heights::valid)?;
        (!self.truncated && !self.doubtful).then(|| heights.tallest_margin())
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Assessment {
    pub level: VertebralLevel,
    pub wedge: Option<f64>,
    pub biconcave: Option<f64>,
    pub crush: Option<f64>,
    pub loss: Option<f64>,
    pub deformity: Option<Deformity>,
    pub grade: Option<u8>,
    pub ungraded: Option<Ungraded>,
}
pub fn genant_grade(loss: f64) -> u8 {
    const EPSILON: f64 = 1e-9;
    if !(loss >= 0.20 - EPSILON) {
        0
    } else if loss < 0.25 - EPSILON {
        1
    } else if loss <= 0.40 + EPSILON {
        2
    } else {
        3
    }
}
fn fraction_lost(height: f64, reference: f64) -> f64 {
    (1.0 - height / reference).max(0.0)
}
pub fn assess(vertebrae: &[Vertebra]) -> Vec<Assessment> {
    vertebrae
        .iter()
        .map(|v| {
            let mut out = Assessment {
                level: v.level,
                wedge: None,
                biconcave: None,
                crush: None,
                loss: None,
                deformity: None,
                grade: None,
                ungraded: None,
            };
            let Some(heights) = v.heights.filter(Heights::valid) else {
                out.ungraded = Some(Ungraded::NotMeasured);
                return out;
            };
            let tallest = heights.tallest_margin();
            let wedge = fraction_lost(heights.anterior_mm.min(heights.posterior_mm), tallest);
            let biconcave = fraction_lost(heights.middle_mm, tallest);
            let neighbours: Vec<f64> = vertebrae
                .iter()
                .filter(|n| (n.level.index() - v.level.index()).abs() == 1)
                .filter_map(Vertebra::reference_height)
                .collect();
            let crush = (!neighbours.is_empty()).then(|| {
                fraction_lost(
                    tallest,
                    neighbours.iter().sum::<f64>() / neighbours.len() as f64,
                )
            });
            out.wedge = Some(wedge);
            out.biconcave = Some(biconcave);
            out.crush = crush;
            let mut loss = wedge;
            let mut deformity = Deformity::Wedge;
            if biconcave > loss {
                (loss, deformity) = (biconcave, Deformity::Biconcave);
            }
            if let Some(crush) = crush
                && crush > loss
            {
                (loss, deformity) = (crush, Deformity::Crush);
            }
            out.loss = Some(loss);
            out.deformity = (loss > 0.0).then_some(deformity);
            out.ungraded = if !v.level.gradable() {
                Some(Ungraded::OutOfRange)
            } else if v.truncated {
                Some(Ungraded::Truncated)
            } else if v.doubtful {
                Some(Ungraded::Doubtful)
            } else {
                None
            };
            if out.ungraded.is_none() {
                out.grade = Some(genant_grade(loss));
            }
            out
        })
        .collect()
}
fn fit_line(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    if points.len() < 2 {
        return None;
    }
    let mean_x = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mean_x).powi(2)).sum();
    if !(sxx > 0.0) {
        return None;
    }
    let sxy: f64 = points.iter().map(|p| (p.0 - mean_x) * (p.1 - mean_y)).sum();
    let b = sxy / sxx;
    Some((mean_y - b * mean_x, b))
}
pub fn heights_from_sagittal_mask(
    mask: &[bool],
    columns: usize,
    row_spacing_mm: f64,
    anterior_at_low_columns: bool,
) -> Result<MaskHeights, Error> {
    let refuse = |detail: &str| Error::wrap(ERR_VERTEBRAL_BODY_MASK, detail);
    if columns == 0 || mask.is_empty() || !mask.len().is_multiple_of(columns) {
        return Err(refuse("the mask is not a whole image"));
    }
    if !(row_spacing_mm > 0.0) || !row_spacing_mm.is_finite() {
        return Err(refuse("the row spacing must be positive"));
    }
    let rows = mask.len() / columns;
    let mut extent: Vec<Option<(usize, usize)>> = vec![None; columns];
    for (row, line) in mask.chunks(columns).enumerate() {
        for (column, &on) in line.iter().enumerate() {
            if on {
                extent[column] = Some(match extent[column] {
                    Some((top, _)) => (top, row),
                    None => (row, row),
                });
            }
        }
    }
    let Some(first) = extent.iter().position(Option::is_some) else {
        return Err(refuse("the mask is empty"));
    };
    let last = extent.iter().rposition(Option::is_some).unwrap_or(first);
    let width = last - first + 1;
    if width < 10 {
        return Err(refuse("the body is narrower than 10 columns"));
    }
    let band = |from: f64, to: f64| -> Vec<(f64, usize, usize)> {
        let lo = first as f64 + from * width as f64;
        let hi = first as f64 + to * width as f64;
        (first..=last)
            .filter(|&c| (c as f64 + 0.5) >= lo && (c as f64 + 0.5) <= hi)
            .filter_map(|c| extent[c].map(|(top, bottom)| (c as f64 + 0.5, top, bottom)))
            .collect()
    };
    let mut margins = band(0.05, 0.20);
    margins.extend(band(0.80, 0.95));
    let upper: Vec<(f64, f64)> = margins.iter().map(|&(x, top, _)| (x, top as f64)).collect();
    let lower: Vec<(f64, f64)> = margins
        .iter()
        .map(|&(x, _, bottom)| (x, bottom as f64 + 1.0))
        .collect();
    let (Some(upper), Some(lower)) = (fit_line(&upper), fit_line(&lower)) else {
        return Err(refuse("the endplates cannot be fitted"));
    };
    let height_at = |x: f64| ((lower.0 + lower.1 * x) - (upper.0 + upper.1 * x)) * row_spacing_mm;
    let low_margin = height_at(first as f64);
    let high_margin = height_at(last as f64 + 1.0);
    let mut central: Vec<usize> = band(0.45, 0.55)
        .iter()
        .map(|&(_, top, bottom)| bottom - top + 1)
        .collect();
    if central.is_empty() {
        return Err(refuse("the middle of the body is empty"));
    }
    central.sort_unstable();
    let middle = central[central.len() / 2] as f64 * row_spacing_mm;
    let (anterior, posterior) = if anterior_at_low_columns {
        (low_margin, high_margin)
    } else {
        (high_margin, low_margin)
    };
    let heights = Heights {
        anterior_mm: anterior,
        middle_mm: middle,
        posterior_mm: posterior,
    };
    if !heights.valid() {
        return Err(refuse("a height is not positive"));
    }
    let touches_edge = first == 0
        || last + 1 == columns
        || extent
            .iter()
            .flatten()
            .any(|&(top, bottom)| top == 0 || bottom + 1 == rows);
    Ok(MaskHeights {
        heights,
        touches_edge,
    })
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaskHeights {
    pub heights: Heights,
    pub touches_edge: bool,
}
#[cfg(test)]
mod tests {
    use super::*;
    fn level(name: &str) -> VertebralLevel {
        VertebralLevel::parse(name).unwrap()
    }
    fn vertebra(name: &str, a: f64, m: f64, p: f64) -> Vertebra {
        Vertebra {
            level: level(name),
            heights: Some(Heights {
                anterior_mm: a,
                middle_mm: m,
                posterior_mm: p,
            }),
            truncated: false,
            doubtful: false,
        }
    }
    #[test]
    fn levels_are_named_and_shifted() {
        assert_eq!(level("C1").index(), 0);
        assert_eq!(level("t4"), VertebralLevel::T4);
        assert_eq!(level(" L5 "), VertebralLevel::L5);
        assert_eq!(level("T12").shifted(1), Some(level("L1")));
        assert_eq!(level("C7").shifted(1).unwrap().name(), "T1");
        assert_eq!(level("L6").shifted(1), None);
        assert_eq!(level("C1").shifted(-1), None);
        for index in 0..=24 {
            let l = VertebralLevel::from_index(index).unwrap();
            assert_eq!(VertebralLevel::parse(&l.name()), Some(l));
        }
        assert!(VertebralLevel::parse("T13").is_none());
        assert!(VertebralLevel::parse("S1").is_none());
        assert!(VertebralLevel::parse("L").is_none());
        assert!(!level("T3").gradable());
        assert!(level("T4").gradable());
        assert!(level("L5").gradable());
        assert!(!level("L6").gradable());
    }
    #[test]
    fn the_grade_limits_are_those_of_the_method() {
        assert_eq!(genant_grade(0.0), 0);
        assert_eq!(genant_grade(0.199), 0);
        assert_eq!(genant_grade(0.20), 1);
        assert_eq!(genant_grade(0.249), 1);
        assert_eq!(genant_grade(0.25), 2);
        assert_eq!(genant_grade(0.40), 2);
        assert_eq!(genant_grade(0.401), 3);
        assert_eq!(genant_grade(f64::NAN), 0);
        assert_eq!(genant_grade(1.0 - 21.0 / 30.0), 2);
        assert_eq!(genant_grade(1.0 - 22.5 / 30.0), 2);
        assert_eq!(genant_grade(1.0 - 18.0 / 30.0), 2);
    }
    #[test]
    fn a_spine_phantom_gets_its_losses_and_grades() {
        let spine = [
            vertebra("T10", 30.0, 30.0, 30.0),
            vertebra("T11", 16.5, 16.5, 16.5),
            vertebra("T12", 30.0, 30.0, 30.0),
            vertebra("L1", 21.0, 25.5, 30.0),
            vertebra("L2", 30.0, 29.0, 30.0),
            vertebra("L3", 30.0, 22.0, 30.0),
            vertebra("L4", 30.0, 30.0, 30.0),
        ];
        let a = assess(&spine);
        let of = |name: &str| *a.iter().find(|x| x.level == level(name)).unwrap();
        let l1 = of("L1");
        assert!((l1.wedge.unwrap() - 0.30).abs() < 1e-12);
        assert!((l1.biconcave.unwrap() - 0.15).abs() < 1e-12);
        assert_eq!(l1.deformity, Some(Deformity::Wedge));
        assert_eq!(l1.grade, Some(2));
        let l3 = of("L3");
        assert!((l3.loss.unwrap() - 8.0 / 30.0).abs() < 1e-12);
        assert_eq!(l3.deformity, Some(Deformity::Biconcave));
        assert_eq!(l3.grade, Some(2));
        let t11 = of("T11");
        assert_eq!(t11.wedge, Some(0.0));
        assert!((t11.crush.unwrap() - 0.45).abs() < 1e-12);
        assert_eq!(t11.deformity, Some(Deformity::Crush));
        assert_eq!(t11.grade, Some(3));
        let t10 = of("T10");
        assert_eq!(t10.loss, Some(0.0));
        assert_eq!(t10.deformity, None);
        assert_eq!(t10.grade, Some(0));
        let l2 = of("L2");
        assert!((l2.loss.unwrap() - 1.0 / 30.0).abs() < 1e-12);
        assert_eq!(l2.grade, Some(0));
    }
    #[test]
    fn vertebrae_without_a_grade_say_why() {
        let mut t3 = vertebra("T3", 14.0, 16.0, 20.0);
        let mut cut = vertebra("L5", 20.0, 25.0, 30.0);
        cut.truncated = true;
        let mut doubtful = vertebra("L4", 20.0, 25.0, 30.0);
        doubtful.doubtful = true;
        let missing = Vertebra {
            level: level("L3"),
            heights: None,
            truncated: false,
            doubtful: false,
        };
        let bad = vertebra("L2", 20.0, 0.0, 30.0);
        let a = assess(&[t3, cut, doubtful, missing, bad]);
        assert_eq!(a[0].ungraded, Some(Ungraded::OutOfRange));
        assert_eq!(a[0].grade, None);
        assert!((a[0].loss.unwrap() - 0.3).abs() < 1e-12, "the loss is kept");
        assert_eq!(a[1].ungraded, Some(Ungraded::Truncated));
        assert_eq!(a[1].grade, None);
        assert_eq!(a[2].ungraded, Some(Ungraded::Doubtful));
        assert_eq!(a[3].ungraded, Some(Ungraded::NotMeasured));
        assert_eq!(a[3].loss, None);
        assert_eq!(a[4].ungraded, Some(Ungraded::NotMeasured));
        assert_eq!(a[2].crush, None, "L4 lies between L5 (cut) and L3 (none)");
        t3.level = level("T4");
        assert_eq!(assess(&[t3])[0].grade, Some(2));
        assert_eq!(assess(&[t3])[0].crush, None);
    }
    fn wedge_mask(columns: usize, rows: usize, offset: (usize, usize)) -> Vec<bool> {
        let mut mask = vec![false; columns * rows];
        for c in 0..60usize {
            let height = 42.0 + 18.0 * (c as f64 + 0.5) / 60.0;
            let top = 60.0 - height;
            for r in 0..60usize {
                if r as f64 + 0.5 >= top {
                    mask[(r + offset.1) * columns + c + offset.0] = true;
                }
            }
        }
        mask
    }
    #[test]
    fn a_wedge_mask_gives_its_heights_and_grade_2() {
        let mask = wedge_mask(100, 80, (20, 10));
        let m = heights_from_sagittal_mask(&mask, 100, 0.5, true).unwrap();
        assert!(!m.touches_edge);
        let h = m.heights;
        assert!((h.anterior_mm - 21.0).abs() <= 0.5, "{h:?}");
        assert!((h.posterior_mm - 30.0).abs() <= 0.5, "{h:?}");
        assert!((h.middle_mm - 25.5).abs() <= 0.5, "{h:?}");
        let a = assess(&[Vertebra {
            level: level("L1"),
            heights: Some(h),
            truncated: m.touches_edge,
            doubtful: false,
        }])[0];
        assert!((a.loss.unwrap() - 0.30).abs() < 0.02, "{a:?}");
        assert_eq!(a.deformity, Some(Deformity::Wedge));
        assert_eq!(a.grade, Some(2));
        let mirrored: Vec<bool> = mask
            .chunks(100)
            .flat_map(|row| row.iter().rev().copied())
            .collect();
        let m = heights_from_sagittal_mask(&mirrored, 100, 0.5, false).unwrap();
        assert!((m.heights.anterior_mm - 21.0).abs() <= 0.5);
        assert!((m.heights.posterior_mm - 30.0).abs() <= 0.5);
    }
    #[test]
    fn a_mask_at_the_edge_is_reported_and_bad_masks_refused() {
        let mask = wedge_mask(60, 60, (0, 0));
        let m = heights_from_sagittal_mask(&mask, 60, 0.5, true).unwrap();
        assert!(m.touches_edge);
        for (mask, columns) in [
            (vec![false; 100], 10usize),
            (vec![true; 5 * 20], 5),
            (vec![true; 7], 3),
            (Vec::new(), 4),
        ] {
            let err = heights_from_sagittal_mask(&mask, columns, 0.5, true).unwrap_err();
            assert!(err.is(ERR_VERTEBRAL_BODY_MASK), "{err}");
        }
        assert!(heights_from_sagittal_mask(&mask, 60, 0.0, true).is_err());
    }
}
