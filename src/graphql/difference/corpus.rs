//! The frames that every reader has to judge alike: the browser, and `follow`
//! in each build that has it, with the engine or without.

use serde_json::Value as Json;

use super::follow;

#[test]
fn each_frame_of_the_corpus_shows_what_it_says() {
    let corpus = include_str!("../../../tests/fixtures/live-difference-corpus.json");
    let corpus: Vec<Json> = serde_json::from_str(corpus).unwrap();
    let (mut read, mut last) = (None, None);
    for entry in &corpus {
        if read != Some(&entry["read"]) {
            (read, last) = (Some(&entry["read"]), None);
        }
        last = follow(last.as_ref(), entry["sent"].clone());
        assert_eq!(
            last.as_ref().unwrap_or(&Json::Null),
            &entry["shows"],
            "{read:?}"
        );
    }
    assert!(corpus.iter().any(|entry| entry["shows"].is_null()));
}
