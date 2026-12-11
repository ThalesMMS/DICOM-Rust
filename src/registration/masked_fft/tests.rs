use super::*;
use std::sync::atomic::AtomicBool;
fn samples(n: usize) -> Vec<Complex> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    (0..n)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let re = (state >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
            let im = ((state >> 3) & 0xffff) as f64 / 65536.0;
            Complex::new(re, im)
        })
        .collect()
}
fn transformed(size: [usize; 3], workers: usize, inverse: bool) -> Vec<Complex> {
    let mut a = samples(size.iter().product());
    let mut line = vec![Complex::default(); size.into_iter().max().unwrap_or(1)];
    axes(
        Context::background(),
        &mut a,
        size,
        &mut line,
        workers,
        inverse,
    )
    .expect("transform");
    a
}
fn same_bits(a: &[Complex], b: &[Complex]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.re.to_bits() == y.re.to_bits() && x.im.to_bits() == y.im.to_bits())
}
#[test]
fn threads_give_the_bits_of_one_thread() {
    for size in [[128, 64, 128], [1024, 512, 2]] {
        for inverse in [false, true] {
            let one = transformed(size, 1, inverse);
            for workers in [2, 4, 7] {
                let many = transformed(size, workers, inverse);
                assert!(same_bits(&one, &many), "{size:?} with {workers} workers");
            }
        }
    }
}
#[test]
fn a_small_transform_stays_on_the_calling_thread() {
    let size = [32, 16, 8];
    assert!(same_bits(
        &transformed(size, 1, false),
        &transformed(size, 64, false)
    ));
}
#[test]
fn a_canceled_context_stops_the_threads() {
    let size = [128, 64, 128];
    let mut a = samples(size.iter().product());
    let mut line = vec![Complex::default(); 128];
    let flag = AtomicBool::new(true);
    let err = axes(
        Context::with_cancel(&flag),
        &mut a,
        size,
        &mut line,
        4,
        false,
    )
    .expect_err("canceled");
    assert_eq!(err.to_string(), RegError::canceled().to_string());
}
