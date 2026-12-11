use crate::harness::{Runner, Work};
use crate::inputs::Inputs;
use dicom_rust::mesh::surface_nets::{DenseLabelField, SurfaceNetsOptions, extract_labels};
use dicom_rust::optimize::Context;
use dicom_rust::registration::{
    Image, MaskedFftOptions, MaskedFftResult, Matrix3, SyNLevel, SyNOptions, SyNResult,
    estimate_masked_fft_translation, syn,
};
use dicom_rust::render::GeometryAffine;
use dicom_rust::render::vec3::Vec3;
pub const NAMES: &[&str] = &[
    "mesh/surface_nets/labels256",
    "registration/syn/32x32x32",
    "registration/masked_fft/64x64x32",
];
const LABELS: usize = 256;
const SYN: usize = 32;
const FFT: [usize; 3] = [64, 64, 32];
fn label_volume() -> DenseLabelField {
    let n = LABELS;
    let c = n as f64 / 2.0;
    let mut labels = vec![0u32; n * n * n];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let (dx, dy, dz) = (x as f64 - c, y as f64 - c, z as f64 - c);
                let r = (dx * dx + dy * dy + dz * dz).sqrt();
                labels[(z * n + y) * n + x] = if r < 0.15 * n as f64 {
                    3
                } else if r < 0.3 * n as f64 {
                    if dx > 0.0 { 1 } else { 2 }
                } else {
                    0
                };
            }
        }
    }
    DenseLabelField {
        size: [n as i64; 3],
        affine: GeometryAffine([
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]),
        labels,
    }
}
fn surface(field: &DenseLabelField) -> dicom_rust::mesh::surface_nets::LabelSurface {
    let options = SurfaceNetsOptions {
        iterations: -1,
        max_triangles: -1,
        max_bytes: -1,
        ..SurfaceNetsOptions::default()
    };
    extract_labels(field, &options).expect("label surface")
}
fn blob(size: [usize; 3], shift: f64) -> Image {
    let mut data = vec![0f32; size[0] * size[1] * size[2]];
    let c = size.map(|n| n as f64 / 2.0);
    let s = (size[2] as f64 / 4.0).powi(2);
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                let (dx, dy, dz) = (x as f64 - c[0] - shift, y as f64 - c[1], z as f64 - c[2]);
                let r2 = dx * dx + 1.3 * dy * dy + 0.8 * dz * dz;
                let texture = ((x * 7 + y * 13 + z * 5) % 11) as f64 * 0.01;
                data[(z * size[1] + y) * size[0] + x] =
                    (100.0 * (-r2 / s).exp() + 20.0 * (-r2 / (4.0 * s)).exp() + texture) as f32;
            }
        }
    }
    image(size, data)
}
fn image(size: [usize; 3], data: Vec<f32>) -> Image {
    Image::new(
        size.map(|n| n as i64),
        data,
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 1.0),
        Matrix3::identity(),
    )
    .expect("image")
}
fn mask(size: [usize; 3]) -> Image {
    let mut data = vec![0f32; size[0] * size[1] * size[2]];
    for z in 2..size[2] - 2 {
        for y in 2..size[1] - 2 {
            for x in 2..size[0] - 2 {
                data[(z * size[1] + y) * size[0] + x] = 1.0;
            }
        }
    }
    image(size, data)
}
fn run_syn(fixed: &Image, moving: &Image) -> SyNResult {
    let mut options = SyNOptions {
        levels: vec![
            SyNLevel {
                shrink: 2,
                iterations: 6,
                smoothing_sigma_mm: 1.0,
            },
            SyNLevel {
                shrink: 1,
                iterations: 4,
                smoothing_sigma_mm: 0.0,
            },
        ],
        update_sigma_mm: 1.5,
        ..SyNOptions::default()
    };
    options.correlation.radius = [2, 2, 2];
    syn(Context::background(), Some(fixed), Some(moving), options).expect("syn")
}
fn run_fft(fixed: &Image, moving: &Image, mask: &Image) -> MaskedFftResult {
    estimate_masked_fft_translation(
        Context::background(),
        Some(fixed),
        Some(moving),
        Some(mask),
        Some(mask),
        MaskedFftOptions::default(),
    )
    .expect("masked FFT")
}
pub fn run(r: &mut Runner, _inp: &Inputs) {
    if !r.any_selected(NAMES) {
        return;
    }
    if r.selected(NAMES[0]) {
        let field = label_volume();
        let voxels = Work::Pixels((LABELS * LABELS * LABELS) as u64);
        r.bench(NAMES[0], voxels, || surface(&field));
    }
    if r.selected(NAMES[1]) {
        let (fixed, moving) = (blob([SYN; 3], 0.0), blob([SYN; 3], 1.5));
        let iterations = Work::Items(10);
        r.bench(NAMES[1], iterations, || run_syn(&fixed, &moving));
    }
    if r.selected(NAMES[2]) {
        let (fixed, moving, mask) = (blob(FFT, 0.0), blob(FFT, 2.0), mask(FFT));
        let padded = Work::Pixels((8 * FFT[0] * FFT[1] * FFT[2]) as u64);
        r.bench(NAMES[2], padded, || run_fft(&fixed, &moving, &mask));
    }
}
pub fn check(_inp: &Inputs) -> Result<(), String> {
    let s = surface(&label_volume());
    if s.labels != [1, 2, 3] || s.unresolved_cells != 0 {
        return Err(format!(
            "label surface: labels {:?}, {} unresolved cells",
            s.labels, s.unresolved_cells
        ));
    }
    for label in &s.labels {
        let closed = s
            .label_mesh(*label)
            .is_some_and(|m| m.check_closure().closed());
        if !closed {
            return Err(format!("the surface of label {label} is not closed"));
        }
    }
    let result = run_syn(&blob([SYN; 3], 0.0), &blob([SYN; 3], 1.5));
    let moved = result
        .fixed_to_moving
        .as_ref()
        .is_some_and(|f| f.vectors.iter().any(|v| v.x.is_finite() && v.x.abs() > 0.1));
    if !moved || result.levels.len() != 2 {
        return Err("the SyN run moved nothing".into());
    }
    let shift = run_fft(&blob(FFT, 0.0), &blob(FFT, 2.0), &mask(FFT));
    if shift.index_shift != [2, 0, 0] {
        return Err(format!("masked FFT shift {:?}", shift.index_shift));
    }
    Ok(())
}
