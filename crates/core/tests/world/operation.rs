//! Every operation that writes heads here, branches of origin or a merge at the host, with the functions that do it.
//! `git_door.rs` finds one that is in no line, and `oracle_stack_others.rs` has a driver and a quiet run for each: a new
//! operation is a line here and an arm there.

macro_rules! operations {
    ($($name:ident: $($door:literal),+;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Operation { $($name,)* }

        impl Operation {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            pub fn doors(self) -> &'static [&'static str] {
                match self { $(Self::$name => &[$($door),+],)* }
            }
        }
    };
}

operations! {
    Create: "hop::create";
    Checkout: "hop::go", "hop::hop", "hop::hop_back";
    Amend: "git::apply_and_amend";
    Track: "stack::track", "stack::track_known", "stack::new_pr", "stack::untrack", "stack::untrack_with",
        "stack::dismiss_offer", "stack::undismiss", "stack::set_pr_text", "placed::follow";
    Retarget: "stack::retarget";
    PutOn: "stack::put_on";
    Pull: "pull::pull_as", "pull::pull_remote";
    PullTrunk: "git::fast_forward_branch";
    PushBranch: "stack::push_branch", "stack::push_branch_with";
    PushUpTo: "stack::submit_up_to", "stack::submit_local", "stack::submit_current_branch", "stack::submit_onto",
        "stack::resubmit";
    PushStack: "stack::submit_stack";
    PushNamed: "stack::submit_named";
    PushAll: "stack::submit_all", "stack::submit_all_as";
    PushTrunk: "stack::push_trunk";
    PushOver: "stack::push_over_seen", "stack::push_over", "stack::push_over_rewriting";
    Restack: "stack::restack_seen", "stack::restack";
    Update: "stack::update", "stack::update_seen";
    MergeIn: "stack::sync_pr";
    Fold: "fold::run";
    Rename: "rename::run";
    Sync: "stack::sync", "stack::sync_agreed", "stack::sync_after_merge";
    Refresh: "stack::tidy", "stack::tidy_agreed", "stack::tidy_heard";
    CleanUp: "stack::clean_up_shown", "stack::clean_up";
    LeaveMerged: "stack::cleanup_merged_branch";
    Delete: "stack::delete_seen";
    RetireWorktree: "stack::retire_worktree", "git::remove_worktree";
    Decline: "decline::run";
    DeclineStack: "decline::run";
    MergeOne: "merge::one";
    MergeStack: "merge::run", "merge::run_as", "merge::sync_after";
    Schedule: "merge::schedule";
    Undo: "journal::undo";
}
