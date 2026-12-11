use super::parse_numeric_zone;
#[test]
fn offsets_within_the_standard_range_are_applied() {
    assert_eq!(parse_numeric_zone("+0000"), Some(0));
    assert_eq!(parse_numeric_zone("+1400"), Some(14 * 3600));
    assert_eq!(parse_numeric_zone("-1200"), Some(-12 * 3600));
    assert_eq!(parse_numeric_zone("+0545"), Some(5 * 3600 + 45 * 60));
    assert_eq!(parse_numeric_zone("-0930"), Some(-(9 * 3600 + 30 * 60)));
}
#[test]
fn offsets_outside_the_standard_range_are_refused() {
    for bad in [
        "-1400", "+1459", "-0000", "-1201", "+1401", "+2400", "+0060", "+1260", "*0100", "+01:0",
    ] {
        assert_eq!(parse_numeric_zone(bad), None, "{bad}");
    }
}
