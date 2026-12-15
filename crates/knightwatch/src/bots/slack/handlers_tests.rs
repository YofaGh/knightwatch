use slack_morphism::prelude::*;

use super::handlers::{auth_reply, failed, no_session, require_user};

fn text_of(c: &SlackMessageContent) -> String {
    serde_json::to_string(c).unwrap()
}

#[test]
fn auth_reply_never_contains_token() {
    for linked in [true, false] {
        let t = text_of(&auth_reply(linked));
        assert!(!t.contains("123456"), "{t}");
    }
    assert!(text_of(&auth_reply(true)).contains("authenticated"));
    assert!(text_of(&auth_reply(false)).contains("failed"));
}

#[test]
fn action_without_linked_user_is_rejected() {
    let r = require_user(&SlackUserId::new("U_NOT_LINKED_ANYWHERE".into()));
    assert_eq!(r.err(), Some(no_session()));
}

#[test]
fn failed_escapes_error_text() {
    let t = text_of(&failed(&"<x> & y"));
    assert!(t.contains("&lt;x&gt; &amp; y"), "{t}");
}
