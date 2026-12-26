use std::num::NonZeroUsize;

use voco_core::Error;
use voco_stt_wenet::{WenetModel, WenetOptions, WenetStt};

#[test]
fn a_directory_without_the_files_is_refused_with_their_address() {
    for model in [WenetModel::Fp32, WenetModel::Int8] {
        let options = WenetOptions::default().with_model(model);
        let Err(Error::Backend(text)) = WenetStt::load("no/such/directory", options) else {
            panic!("it loaded without files");
        };
        assert!(
            model.files().iter().any(|file| text.contains(file.url)),
            "{text}"
        );
    }
}

#[test]
fn the_default_is_the_trained_model_on_one_thread() {
    let options = WenetOptions::default();
    assert_eq!(options.model, WenetModel::Fp32);
    assert_eq!(options.threads, NonZeroUsize::MIN);
}

#[test]
fn each_setter_changes_its_own_setting() {
    let two = NonZeroUsize::MIN.saturating_add(1);
    let options = WenetOptions::default()
        .with_model(WenetModel::Int8)
        .with_threads(two);
    assert_eq!((options.model, options.threads), (WenetModel::Int8, two));
}
