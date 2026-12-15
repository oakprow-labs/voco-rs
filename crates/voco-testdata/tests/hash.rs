use voco_testdata::sha256_hex;

#[test]
fn empty_input() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn abc() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn two_block_message() {
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn output_is_64_lowercase_hex_digits_at_padding_boundaries() {
    for len in [55usize, 56, 63, 64, 65, 119, 120] {
        let digest = sha256_hex(&vec![0x61; len]);
        assert_eq!(digest.len(), 64, "len {len}");
        assert!(
            digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }
}

#[test]
fn one_flipped_bit_changes_the_digest() {
    assert_ne!(
        sha256_hex(&[0u8; 100]),
        sha256_hex(&{
            let mut v = [0u8; 100];
            v[99] = 1;
            v
        })
    );
}
