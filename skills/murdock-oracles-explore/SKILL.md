---
name: murdock-oracles-explore
description: Explore an area of Murdock (or a repository built the same way) for oracle tests — probe the real Rust API to prove each finding, propose a potential oracle and its laws, build it on proptest once the laws are approved, fix confirmed bugs oracle first, and close the gaps cargo-mutants shows until a bug or a design question turns up. Decisions land in docs/oracle.md. Adapted from TanStack's oracles-explore (github.com/TanStack/oracles). Use when the user asks to explore an area with oracles, asks where an oracle would help, or writes "/murdock-oracles-explore <area>".
---

# Explore with oracles

The practice is TanStack's (`packages/oracles/skills/oracles-explore` in TanStack/oracles), on
Murdock's stack: `proptest` for generated histories, `cargo-mutants` for the gap check, and
`docs/oracle.md` for laws, open questions and what was decided. Read that page first.

## Milestones, in order

1. **Findings** from probes of the real code.
2. **A potential oracle** whose laws the user approved.
3. **An oracle** that runs on the code (`crates/<crate>/tests/oracle_<area>_<what>.rs`).
4. **A bug or a design question** it found, or the gaps under the approved laws closed.

Say each one in a line when it is true ("Milestone 2 of 4: laws approved."). The session has no
end of its own: keep going until one of these turns up, then until the user stops.

## Where you stop

Only for a decision that is the user's: which spot, whether a finding is a bug or intended, a
design question, approving the potential laws. Everything between is narration — statements, no
question marks — and work. Several decisions waiting: one numbered list, most important first.

## 1. Look around

With an area named, look there; else present two or three spots. Good spots have a right
answer simpler than the code: parsers and round trips (remote urls, trailers, diff headers), an
ordering rule, a store that changes over a sequence of writes, a promise a decision in `docs/`
states strongly, code fixed more than once:

```sh
git log -i --grep fix --name-only --format= -- 'crates/*/src/*' | grep '\.rs$' | sort | uniq -c | sort -rn | head
```

Skip an internal helper whose only law would restate its code. Rank by how much a bug would hurt.

## 2. Probe

Show "What I'll find out next (no answer needed)" as statements about the code, then a probe
for each. **A probe** is a scratch crate outside the repository that calls the public API and
prints what happens:

```sh
P=$(mktemp -d) && cd "$P" && cargo init -q --name probe
echo 'murdock-core = { path = "<checkout>/crates/core" }' >> Cargo.toml
# src/main.rs calls the function over chosen inputs and prints each answer
CARGO_TARGET_DIR=<checkout>/target cargo run -q
```

Sharing the checkout's `target/` keeps it to seconds. Anything that needs a repository builds
one in a temp dir with `git init`, the way `crates/core/tests/support` does. **Every finding
needs a probe the user can run again**; a claim without one is a suspicion. Probe for the
design too: what holds whatever the input, where it stops holding, which two sources disagree
(the code and a decision, the code and another caller's expectation).

## 3. Propose

A potential oracle owns one public behaviour. Write its potential laws as "for every …"
sentences, each with its **authority** — a decision in `docs/`, a doc comment, a test, or the
user's answer — and its **limit**. Present them and stop for approval.

## 4. Build and run

The oracle file opens with the law card from `docs/oracle.md`, then: the generator (reaching
the rare shapes on purpose), the **model** written from the authority and not from the code,
the `proptest!` laws, and one test proving the check rejects a wrong answer. A law the code
breaks where the user called it a bug: the oracle fails first, then the smallest fix, then it
passes. Where the user has not decided: `#[ignore = "open decision: …"]` and an entry under
**Open** in `docs/oracle.md` with the smallest case.

**Gap check** — the mutants no law notices:

```sh
cargo mutants -p murdock-core --file crates/core/src/<file>.rs --re '<fn name>' \
  -- --test 'oracle_*'
```

A missed mutant is behaviour the oracle does not check. Each is a new law, a limit to write
down, or an equivalent mutant (same behaviour) to say so of.

## 5. Record

Decisions go to the document they belong to (`docs/stacking-model.md`, `docs/ui-flow.md` …)
and a line under **Decided** in `docs/oracle.md` points there; a law beside its code,
with no card, gets a row in the laws table.
Then the repository's usual close: `./scripts/check.sh`, commit, local PR, merge.
