use super::cpr_lumen::{CprLumenOptions, CprLumenSection};
use crate::render::Vec3;
pub fn outer_wall(
    section: &CprLumenSection,
    opts: &CprLumenOptions,
    lower: f64,
    split: f64,
    sample: impl Fn(Vec3) -> Option<f64>,
) -> Option<Vec<[f64; 3]>> {
    let upper = opts.threshold_min;
    if !section.valid
        || !(lower < split && split < upper && upper <= opts.threshold_max)
        || !(1.0..=100.).contains(&opts.radius_mm)
    {
        return None;
    }
    const STEP: f64 = 0.25;
    let mut spokes = Vec::with_capacity(64);
    for i in 0..64 {
        let angle = std::f64::consts::TAU * i as f64 / 64.;
        let delta = section
            .normal
            .scale(angle.cos())
            .add(section.binormal.scale(angle.sin()));
        let mut edges = [0.; 3];
        let mut layer = 0;
        let mut falling = false;
        for j in 0..=(opts.radius_mm / STEP) as usize {
            let r = j as f64 * STEP;
            let v = sample(section.center.add(delta.scale(r)))?;
            if !v.is_finite() || v > opts.threshold_max {
                return None;
            }
            let next = if v >= upper {
                0
            } else if v >= split {
                2
            } else if v >= lower {
                1
            } else {
                3
            };
            if layer == 2 && next == 1 {
                if edges[0] == edges[1] && r - edges[0] <= 1. {
                    layer = 1;
                    continue;
                }
                falling = true;
            }
            if falling {
                if next == 1 {
                    if edges[2] == 0. {
                        edges[2] = r;
                    }
                    if r - edges[2] >= 1. {
                        return None;
                    }
                    continue;
                }
                if next != 3 {
                    return None;
                }
            }
            if next == layer {
                continue;
            }
            if j == 0 || next < layer || (next == 3 && layer != 2) {
                return None;
            }
            edges[layer..next].fill(r - STEP * 0.5);
            layer = next;
            if layer == 3 {
                break;
            }
        }
        if layer != 3 {
            return None;
        }
        spokes.push(edges);
    }
    Some(spokes)
}
pub fn outer_diameter(spokes: &[[f64; 3]]) -> Option<f64> {
    if spokes.len() != 64 {
        return None;
    }
    let mut points = Vec::with_capacity(64);
    let mut diameter: f64 = 0.;
    for (i, &[a, b, c]) in spokes.iter().enumerate() {
        if !(0. < a && a <= b && b < c && c <= 100.) {
            return None;
        }
        let theta = i as f64 * std::f64::consts::TAU / 64.;
        let (x, y) = (c * theta.cos(), c * theta.sin());
        for &(u, v) in &points {
            diameter = diameter.max(f64::hypot(x - u, y - v));
        }
        points.push((x, y));
    }
    Some(diameter)
}
#[test]
fn outer_wall_phantom() {
    let section = CprLumenSection {
        valid: true,
        normal: Vec3::new(1., 0., 0.),
        binormal: Vec3::new(0., 1., 0.),
        ..Default::default()
    };
    let mut opts = CprLumenOptions {
        threshold_min: 150.,
        threshold_max: 500.,
        radius_mm: 30.,
        ..Default::default()
    };
    let rings = |p: Vec3| {
        Some(match p.x.hypot(p.y) {
            r if r < 8. => 300.,
            r if r < 17. => 40.,
            r if r < 20. => 90.,
            _ => -100.,
        })
    };
    let mut s = outer_wall(&section, &opts, 10., 70., rings).unwrap();
    for r in &s {
        for (actual, expected) in r.iter().zip([8., 17., 20.]) {
            assert!((actual - expected).abs() <= 0.125);
        }
    }
    assert!((outer_diameter(&s).unwrap() - 40.).abs() <= 0.251);
    s[0][2] = 22.;
    assert!((outer_diameter(&s).unwrap() - 42.).abs() < 0.2);
    s[0][2] = 16.;
    assert_eq!(outer_diameter(&s), None);
    let smooth = |p: Vec3| {
        let r = p.x.hypot(p.y);
        let x = r.floor();
        let lo = rings(Vec3::new(x, 0., 0.))?;
        let hi = rings(Vec3::new(x + 1., 0., 0.))?;
        Some(lo + (hi - lo) * (r - x))
    };
    let ramp = outer_wall(&section, &opts, 10., 70., smooth).unwrap();
    assert!((outer_diameter(&ramp).unwrap() - 39.).abs() <= 0.5);
    opts.radius_mm = 19.;
    assert!(outer_wall(&section, &opts, 10., 70., rings).is_none());
}
