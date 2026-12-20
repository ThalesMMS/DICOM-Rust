#![forbid(unsafe_code)]
use crate::object::{Object, Tag};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub series: String,
    pub categories: BTreeMap<String, String>,
    pub numbers: BTreeMap<String, f64>,
}
fn text(o: &Object, g: u16, e: u16) -> String {
    o.get_strings(Tag::new(g, e))
        .unwrap_or_default()
        .join("/")
        .trim()
        .to_uppercase()
}
fn skip(value: &str) -> bool {
    value.split(|c: char| !c.is_alphanumeric()).any(|w| {
        matches!(
            w,
            "LOCALIZER" | "LOCALISER" | "SCOUT" | "SURVEY" | "CALIBRATION" | "CALIB" | "DERIVED"
        )
    })
}
pub fn samples(ds: &Object) -> Vec<Sample> {
    let mut series = text(ds, 8, 0x103e);
    let protocol = text(ds, 0x18, 0x1030);
    if series.is_empty() {
        series = protocol.clone();
    }
    if text(ds, 8, 0x60) != "MR"
        || series.is_empty()
        || skip(&text(ds, 8, 8))
        || skip(&series)
        || skip(&protocol)
    {
        return vec![];
    }
    let shared = ds
        .get_sequence(Tag::new(0x5200, 0x9229))
        .unwrap_or_default();
    let frames = ds
        .get_sequence(Tag::new(0x5200, 0x9230))
        .unwrap_or_default();
    (0..frames.len().max(1))
        .filter_map(|i| {
            let mut sample = Sample {
                series: series.clone(),
                ..Default::default()
            };
            for (name, g, e) in [
                ("sequence", 0x18, 0x20),
                ("sequence", 0x18, 0x9005),
                ("acquisition", 0x18, 0x23),
                ("contrast", 0x18, 0x10),
            ] {
                let v = text(ds, g, e);
                if !v.is_empty() {
                    sample.categories.insert(name.into(), v);
                }
            }
            extract(ds, &mut sample);
            for group in shared.first().into_iter().chain(frames.get(i)) {
                for (g, e) in [
                    (0x18, 0x9112),
                    (0x18, 0x9114),
                    (0x18, 0x9115),
                    (0x18, 0x9117),
                    (0x18, 0x9119),
                    (0x18, 0x9125),
                    (0x18, 0x9226),
                    (0x20, 0x9116),
                    (0x28, 0x9110),
                ] {
                    if let Some(items) = group.get_sequence(Tag::new(g, e)) {
                        for item in items {
                            if skip(&text(&item, 8, 0x9007)) {
                                return None;
                            }
                            extract(&item, &mut sample);
                        }
                    }
                }
            }
            for axis in ["row", "column"] {
                if let (Some(n), Some(mm)) = (
                    sample.numbers.get(axis),
                    sample.numbers.get(&format!("pixel {axis} mm")),
                ) {
                    sample.numbers.insert(format!("FOV {axis} mm"), n * mm);
                }
            }
            Some(sample)
        })
        .collect()
}
fn extract(ds: &Object, s: &mut Sample) {
    for (name, tag) in [
        ("TR ms", 0x80),
        ("TE ms", 0x81),
        ("TE ms", 0x9082),
        ("TI ms", 0x82),
        ("TI ms", 0x9079),
        ("flip deg", 0x1314),
        ("ETL", 0x91),
        ("NEX", 0x83),
        ("thickness mm", 0x50),
        ("spacing mm", 0x88),
        ("bandwidth Hz/pixel", 0x95),
        ("field T", 0x87),
        ("b s/mm2", 0x9087),
    ] {
        let t = Tag::new(0x18, tag);
        if let Ok(n) = ds.get_float(t).or_else(|_| ds.get_int(t).map(|v| v as f64))
            && n.is_finite()
        {
            s.numbers.insert(name.into(), n);
        }
    }
    for (name, tag) in [("row", 0x10), ("column", 0x11)] {
        if let Ok(n) = ds.get_int(Tag::new(0x28, tag))
            && n > 0
        {
            s.numbers.insert(name.into(), n as f64);
        }
    }
    if let Ok(v) = ds.get_floats(Tag::new(0x28, 0x30))
        && v.len() == 2
        && v.iter().all(|x| x.is_finite() && *x > 0.)
    {
        s.numbers.insert("pixel row mm".into(), v[0]);
        s.numbers.insert("pixel column mm".into(), v[1]);
    }
    if let Ok(v) = ds.get_floats(Tag::new(0x20, 0x37))
        && v.len() == 6
    {
        let n = [
            v[1] * v[5] - v[2] * v[4],
            v[2] * v[3] - v[0] * v[5],
            v[0] * v[4] - v[1] * v[3],
        ];
        if n.iter().all(|x| x.is_finite())
            && let Some((i, _)) = n
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .filter(|(_, x)| x.abs() > 1e-6)
        {
            s.categories
                .insert("plane".into(), ["SAGITTAL", "CORONAL", "AXIAL"][i].into());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{
        Vr,
        element_setters::{sequence_element, string_element},
    };
    fn put(d: &mut Object, g: u16, e: u16, vr: Vr, v: &str) {
        d.put(string_element(Tag::new(g, e), vr, &[v.into()]).unwrap())
    }
    #[test]
    fn enhanced_frames_override_shared_timing_and_skip_derived() {
        let mut ds = Object::new();
        put(&mut ds, 8, 0x60, Vr::CS, "MR");
        put(&mut ds, 8, 0x103e, Vr::LO, "AX T2");
        put(&mut ds, 0x18, 0x80, Vr::DS, "900");
        assert_eq!(samples(&ds)[0].numbers["TR ms"], 900.);
        let group = |v: &str| {
            let mut t = Object::new();
            put(&mut t, 0x18, 0x80, Vr::DS, v);
            Object::from_elements(vec![sequence_element(Tag::new(0x18, 0x9112), &[Some(&t)])])
        };
        ds.put(sequence_element(
            Tag::new(0x5200, 0x9229),
            &[Some(&group("1000"))],
        ));
        let mut derived = Object::new();
        put(&mut derived, 8, 0x9007, Vr::CS, "DERIVED");
        let last = Object::from_elements(vec![sequence_element(
            Tag::new(0x18, 0x9226),
            &[Some(&derived)],
        )]);
        ds.put(sequence_element(
            Tag::new(0x5200, 0x9230),
            &[Some(&Object::new()), Some(&group("1200")), Some(&last)],
        ));
        assert_eq!(
            samples(&ds)
                .iter()
                .map(|s| s.numbers["TR ms"])
                .collect::<Vec<_>>(),
            [1000., 1200.]
        );
        for v in ["Localizer", "Calibration", "DERIVED"] {
            put(&mut ds, 8, 0x103e, Vr::LO, v);
            assert!(samples(&ds).is_empty());
        }
    }
}
