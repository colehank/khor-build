use super::file_text_json;
use crate::files::FileText;

#[test]
fn file_text_json_preserves_the_exact_legacy_reply_and_escaping() {
    for text in [
        String::new(),
        "quote \" slash \\ newline\n tab\t 雪 🌱\u{2028}".to_owned(),
        "\u{1}".repeat(256 * 1024),
        "s".repeat(12 * 1024 * 1024),
    ] {
        let file = FileText {
            total: u64::MAX,
            at_ms: u64::MAX,
            text,
            cut: true,
            binary: false,
            digest: "abcdef0123456789".repeat(4),
        };
        let original = serde_json::to_string(&file).unwrap();
        assert_eq!(file_text_json(&file).unwrap(), original);
    }
    let binary = FileText {
        total: 10,
        at_ms: 1,
        text: String::new(),
        cut: true,
        binary: true,
        digest: String::new(),
    };
    assert_eq!(
        file_text_json(&binary).unwrap(),
        serde_json::to_string(&binary).unwrap()
    );
}
