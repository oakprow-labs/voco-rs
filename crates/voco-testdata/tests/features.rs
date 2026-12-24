#[test]
fn a_plain_test_run_has_the_fetch_feature_on() {
    const {
        assert!(
            cfg!(feature = "fetch"),
            "the tests behind `fetch` are being skipped"
        );
    }
}
