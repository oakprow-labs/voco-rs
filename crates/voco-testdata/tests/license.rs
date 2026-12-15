use voco_testdata::{Error, LicenseAllowList};

const ALLOWED: &[&str] = &[
    "CC-BY-4.0",
    "CC0-1.0",
    "Apache-2.0",
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "LicenseRef-PublicDomain",
];

const AVOIDED: &[&str] = &[
    "CC-BY-NC-3.0",
    "CC-BY-NC-4.0",
    "CC-BY-SA-3.0",
    "CC-BY-SA-4.0",
    "CC-BY-NC-SA-4.0",
    "GPL-3.0-only",
    "LGPL-2.1-only",
    "AGPL-3.0-only",
    "MPL-2.0",
    "LicenseRef-LDC",
    "LicenseRef-Unknown",
    "",
];

#[test]
fn default_list_allows_the_attribution_only_and_permissive_licences() {
    let list = LicenseAllowList::default();
    for l in ALLOWED {
        assert!(list.allows(l), "{l} should be allowed");
    }
}

#[test]
fn default_list_refuses_every_avoided_licence() {
    let list = LicenseAllowList::default();
    for l in AVOIDED {
        assert!(!list.allows(l), "{l:?} should be refused");
    }
}

#[test]
fn matching_ignores_case_as_spdx_does() {
    let list = LicenseAllowList::default();
    assert!(list.allows("cc-by-4.0"));
    assert!(!list.allows("cc-by-nc-4.0"));
}

#[test]
fn near_misses_are_not_allowed() {
    let list = LicenseAllowList::default();
    assert!(!list.allows("CC-BY-4.0 "));
    assert!(!list.allows("CC-BY"));
    assert!(!list.allows("CC-BY-4.0-NC"));
    assert!(!list.allows("MIT OR GPL-3.0-only"));
}

#[test]
fn custom_list_replaces_the_default() {
    let list = LicenseAllowList::new(["MIT"]);
    assert!(list.allows("MIT"));
    assert!(!list.allows("CC-BY-4.0"));
}

#[test]
fn check_names_the_dataset_and_licence() {
    let list = LicenseAllowList::default();
    assert_eq!(list.check("librispeech", "CC-BY-4.0"), Ok(()));
    assert_eq!(
        list.check("demand", "CC-BY-SA-3.0"),
        Err(Error::LicenseNotAllowed {
            dataset: "demand".into(),
            license: "CC-BY-SA-3.0".into()
        })
    );
}
