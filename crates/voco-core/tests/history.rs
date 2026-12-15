use voco_core::{History, HistoryEntry, Role};

#[test]
fn a_new_history_is_empty() {
    let history = History::new();
    assert!(history.is_empty());
    assert_eq!(history.len(), 0);
    assert_eq!(history.entries(), []);
    assert_eq!(History::default(), history);
}

#[test]
fn entry_constructors_set_role_and_interrupted() {
    let user = HistoryEntry::user("hi");
    assert_eq!(
        (user.role, user.text.as_str(), user.interrupted),
        (Role::User, "hi", false)
    );
    let agent = HistoryEntry::agent("hello");
    assert_eq!(
        (agent.role, agent.text.as_str(), agent.interrupted),
        (Role::Agent, "hello", false)
    );
    let cut = HistoryEntry::interrupted_agent("hel");
    assert_eq!(
        (cut.role, cut.text.as_str(), cut.interrupted),
        (Role::Agent, "hel", true)
    );
}

#[test]
fn entries_keep_their_order() {
    let mut history = History::new();
    history.push(HistoryEntry::user("a"));
    history.push(HistoryEntry::interrupted_agent("b"));
    history.push(HistoryEntry::user("c"));
    assert_eq!(history.len(), 3);
    assert!(!history.is_empty());
    assert_eq!(
        history.entries(),
        [
            HistoryEntry::user("a"),
            HistoryEntry::interrupted_agent("b"),
            HistoryEntry::user("c"),
        ]
    );
}
