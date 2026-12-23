use voco_stt_wenet::WenetModel;

#[test]
fn every_file_is_pinned() {
    for model in [WenetModel::Fp32, WenetModel::Int8] {
        let files = model.files();
        assert_eq!(files.len(), 2);
        for file in files {
            let revision = "/resolve/1e15713049e0cdef7609db97861d87aab5dee117/";
            assert!(file.url.starts_with("https://"));
            assert!(file.url.ends_with(&format!("{revision}{}", file.name)));
            assert!(file.size > 0);
            assert_eq!(file.sha256.len(), 64);
            assert!(
                file.sha256
                    .bytes()
                    .all(|b| b"0123456789abcdef".contains(&b))
            );
        }
    }
}

#[test]
fn the_default_is_the_model_as_trained() {
    assert_eq!(WenetModel::default(), WenetModel::Fp32);
}

#[test]
fn the_models_share_the_token_table() {
    assert_eq!(WenetModel::Fp32.files()[1], WenetModel::Int8.files()[1]);
    assert_ne!(WenetModel::Fp32.files()[0], WenetModel::Int8.files()[0]);
}
