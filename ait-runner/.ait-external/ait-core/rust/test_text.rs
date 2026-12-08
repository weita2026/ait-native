use std::sync::OnceLock;

pub fn text(identifier: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    TEXT.get_or_init(|| {
        serde_json::from_str(include_str!("testdata/locale_text.json"))
            .expect("valid localized test fixtures")
    })
    .get(identifier)
    .and_then(serde_json::Value::as_str)
    .unwrap_or_else(|| panic!("Unknown localized test fixture {identifier}"))
}
