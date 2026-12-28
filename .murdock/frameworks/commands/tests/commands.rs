const COMMANDS: &[Command] = &[
    cmd("diff", diff, DIFF),
    moves("fold", fold_cmd, FOLD),
    other("not-a-command", diff),
];

fn pr_cmd(args: &[&str]) -> Result<()> {
    match args {
        [] | ["--json"] => show(),
        ["title"] => show_title(),
        [field @ ("title" | "description"), value @ ..] => write(field, value),
        ["reviewers"] | ["reviewers", "show"] => reviewers(),
        ["auto-merge", head, rest @ ..] => auto_merge(head, rest),
        [verb @ ("approve" | "request-changes" | "send-review"), args @ ..] => review(verb, args),
        _ => usage(),
    }
}

fn threads_cmd(args: &[&str]) -> Result<()> {
    match args {
        ["resolve", id] => resolve(id),
        _ => usage(),
    }
}
