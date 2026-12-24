#[test]
fn a_plain_test_run_has_the_sonora_feature_on() {
    const {
        assert!(
            cfg!(feature = "sonora"),
            "the tests behind `sonora` are being skipped"
        );
    }
}
