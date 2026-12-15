use slack_morphism::prelude::*;

use super::blocks::*;
use crate::bots::actions::Subsystem;

fn buttons(blocks: &[SlackBlock]) -> Vec<SlackBlockButtonElement> {
    blocks
        .iter()
        .filter_map(|b| match b {
            SlackBlock::Actions(a) => Some(a.elements.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|e| match e {
            SlackActionBlockElement::Button(b) => Some(b),
            _ => None,
        })
        .collect()
}

fn id(b: &SlackBlockButtonElement) -> String {
    b.action_id.clone().map(|a| a.0).unwrap_or_default()
}

fn label(b: &SlackBlockButtonElement) -> String {
    serde_json::to_value(&b.text)
        .unwrap()
        .get("text")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

fn all_messages() -> Vec<Vec<SlackBlock>> {
    let mut v = vec![
        main_menu(),
        top_processes_menu(),
        systemd_menu(),
        docker_menu(),
        settings_menu(),
        polling_menu(),
        tracked_process_actions(1234),
        top_process_actions(1234),
        system_resources_actions(),
        unit_control_actions("getty@tty1.service"),
        docker_container_actions("abc123def456"),
    ];
    for s in [
        Subsystem::ProcessTracker,
        Subsystem::ScreenCapture,
        Subsystem::SystemResources,
        Subsystem::Systemd,
        Subsystem::DockerTracker,
    ] {
        v.push(subsystem_polling_menu(&s));
    }
    v
}

#[test]
fn every_button_action_id_decodes() {
    for msg in all_messages() {
        for b in buttons(&msg) {
            let id = id(&b);
            assert!(id.len() <= 255, "{id}");
            assert!(decode_action(&id).is_some(), "undecodable action id {id}");
        }
    }
}

#[test]
fn action_ids_unique_within_each_message() {
    for msg in all_messages() {
        let ids: Vec<_> = buttons(&msg).iter().map(id).collect();
        let mut dedup = ids.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(ids.len(), dedup.len(), "{ids:?}");
    }
}

#[test]
fn destructive_buttons_have_confirm() {
    let tracked = buttons(&tracked_process_actions(1));
    let kill_tree = tracked
        .iter()
        .find(|b| label(b).contains("Kill Tree"))
        .unwrap();
    assert!(kill_tree.confirm.is_some());
    // every signal button is destructive
    for b in tracked.iter().filter(|b| !label(b).contains("Untrack")) {
        assert!(b.confirm.is_some(), "{}", label(b));
    }
    for b in buttons(&docker_container_actions("x")) {
        let l = label(&b);
        if l.contains("Stop") || l.contains("Kill") {
            assert!(b.confirm.is_some(), "{l}");
        }
    }
    for b in buttons(&unit_control_actions("nginx.service")) {
        let l = label(&b);
        if l.contains("Stop") || l.contains("Restart") {
            assert!(b.confirm.is_some(), "{l}");
        }
    }
    let stop = buttons(&main_menu())
        .into_iter()
        .find(|b| label(b).contains("Stop"))
        .unwrap();
    assert!(stop.confirm.is_some());
}

#[test]
fn safe_buttons_have_no_confirm() {
    let track = buttons(&top_process_actions(1)).remove(0);
    assert!(track.confirm.is_none());
    let untrack = buttons(&tracked_process_actions(1))
        .into_iter()
        .find(|b| label(b).contains("Untrack"))
        .unwrap();
    assert!(untrack.confirm.is_none());
}

#[test]
fn list_blocks_truncate_at_limits() {
    let blocks = text_with_list("h", &vec!["x".to_string(); 200]);
    assert!(blocks.len() <= 50, "{}", blocks.len());
    let last = serde_json::to_string(blocks.last().unwrap()).unwrap();
    assert!(last.contains("and") && last.contains("more"), "{last}");
}

#[test]
fn list_message_keeps_item_groups_whole() {
    let items: Vec<Vec<SlackBlock>> = (0..40)
        .map(|i| {
            let mut g = vec![section(&format!("item {i}"))];
            g.extend(top_process_actions(i));
            g
        })
        .collect();
    let blocks = list_message("h", items);
    assert!(blocks.len() <= 50);
    // header + 24 whole groups of 2 + trailing context
    assert_eq!(blocks.len(), 1 + 24 * 2 + 1);
}

#[test]
fn short_list_has_no_more_line() {
    let blocks = text_with_list("h", &["a".to_string(), "b".to_string()]);
    assert_eq!(blocks.len(), 3);
}

#[test]
fn section_text_is_capped_at_3000_chars() {
    let s = section(&"é".repeat(5000));
    let SlackBlock::Section(s) = s else { panic!() };
    let Some(SlackBlockText::MarkDown(t)) = s.text else {
        panic!()
    };
    assert!(t.text.chars().count() <= 3000);
}

#[test]
fn actions_blocks_have_at_most_25_elements() {
    let many: Vec<_> = (0..60)
        .map(|i| button(&format!("b{i}"), &format!("kw:menu{i}")))
        .collect();
    let blocks = actions(many);
    assert_eq!(blocks.len(), 3);
    for b in &blocks {
        let SlackBlock::Actions(a) = b else { panic!() };
        assert!(a.elements.len() <= 25);
    }
}
