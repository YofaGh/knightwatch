use slack_morphism::prelude::*;

use super::handlers::{auth_reply, failed, handle_alert_action, no_session, require_user};
use crate::bots::{
    actions::AlertCallbackAction,
    mutes::{MuteTarget, is_muted},
};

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

#[tokio::test]
async fn alert_buttons_need_a_linked_user() {
    let stranger = SlackUserId::new("U_NOT_LINKED_ANYWHERE".into());
    let target = MuteTarget::Unit("unlinked-user.service".into());
    for action in [
        AlertCallbackAction::KillConfirmed {
            pid: u32::MAX,
            start_time: 1,
        },
        AlertCallbackAction::Mute(target.clone()),
        AlertCallbackAction::Unmute(target.clone()),
    ] {
        let answer = handle_alert_action(&stranger, action.clone()).await;
        assert_eq!(answer, no_session(), "{action:?}");
    }
    assert!(!is_muted(&target));
}
