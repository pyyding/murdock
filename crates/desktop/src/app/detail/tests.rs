use murdock_core::stack::state::{Action, BranchState};

use super::rail::blocked;

#[test]
fn the_page_carries_the_fix_core_named() {
    let states = [
        BranchState::NeedsUpdate,
        BranchState::Unmergeable { onto: "main".into() },
        BranchState::Conflict,
        BranchState::Open { approved: true, draft: false },
        BranchState::Unpushed { ahead: 1 },
    ];
    for state in states {
        let on_page = blocked(&state, ("feat", "main")).is_some_and(|b| b.restack.is_some());
        assert_eq!(on_page, state.action() == Some(Action::Update), "{state:?}");
    }
    let pending =
        blocked(&BranchState::Unpushed { ahead: 1 }, ("feat", "main")).expect("a local commit blocks merge");
    assert_eq!(pending.says, "1 commit not pushed");
}

#[test]
fn what_it_is_blocked_against_is_named() {
    let moved = blocked(&BranchState::NeedsUpdate, ("feat", "main")).expect("a moved parent blocks");
    assert_eq!(moved.says, "main moved");
    let stuck = blocked(&BranchState::Unmergeable { onto: "main".into() }, ("feat", "main"))
        .expect("a conflict blocks");
    assert_eq!(stuck.says, "conflicts with main");
}
