use super::{DEFAULT_STORAGE_MAX_DATA_SET_BYTES, StorageScpOptions, bounded_storage_options};
#[test]
fn a_zero_data_set_ceiling_is_the_finite_default() {
    let opts = StorageScpOptions::default();
    assert_eq!(opts.max_data_set_bytes, 0);
    let served = bounded_storage_options(&opts);
    assert_eq!(
        served.max_data_set_bytes,
        DEFAULT_STORAGE_MAX_DATA_SET_BYTES
    );
    assert_eq!(DEFAULT_STORAGE_MAX_DATA_SET_BYTES, 2 << 30);
}
#[test]
fn a_set_data_set_ceiling_is_kept() {
    for max in [1, 4 << 20, i64::MAX] {
        let opts = StorageScpOptions {
            max_data_set_bytes: max,
            ..Default::default()
        };
        let served = bounded_storage_options(&opts);
        assert!(matches!(served, std::borrow::Cow::Borrowed(_)));
        assert_eq!(served.max_data_set_bytes, max);
    }
}
