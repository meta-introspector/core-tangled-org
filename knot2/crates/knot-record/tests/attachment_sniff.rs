use knot_record::attachment::AttachmentMime;

#[test]
fn an_iso_bmff_upload_uses_its_brand() {
    let cases: &[(&[u8], &str)] = &[
        (b"\0\0\0\x18ftypavif\0\0\0\0avifmif1", "image/avif"),
        (b"\0\0\0\x18ftypmif1\0\0\0\0avisavif", "image/avif"),
        (b"\0\0\0\x18ftypheic\0\0\0\0mif1heic", "image/heic"),
        (b"\0\0\0\x14ftypmif1\0\0\0\0heix", "image/heic"),
        (b"\0\0\0\x10ftypmif1\0\0\0\0", "image/heif"),
        (b"\0\0\0\x10ftypmsf1\0\0\0\0", "image/heif-sequence"),
        (b"\0\0\0\x14ftypmp42\0\0\0\0isom", "video/mp4"),
    ];
    for (bytes, mime) in cases {
        assert_eq!(AttachmentMime::detected(bytes, "*/*").as_str(), *mime);
    }
}

#[test]
fn an_unknown_brand_leaves_the_hint_alone() {
    let unknown = b"\0\0\0\x10ftypabcdavifheic";
    assert_eq!(
        AttachmentMime::detected(unknown, "application/octet-stream").as_str(),
        "application/octet-stream"
    );
}
