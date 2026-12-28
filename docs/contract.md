# Two versions working together

The phone app and the computers it talks to are updated at different times, by different stores. So
are two computers paired with each other. This page is the promise between them and how it is held.

- **An addition never locks anyone out.** The older side leaves alone what it does not know, and the
  newer side does not offer what the older one cannot do.
- **Only a real break refuses**, and the refusal says which side to update.
- **Nobody has to remember any of this.** A change that breaks a release somebody runs fails
  `scripts/check.sh`, and the failure says what to do instead.

## How a newer answer is read

The phone reads every answer through the contract (`apps/mobile/src/api/fit.ts`), so its screens can
trust their types whatever the computer runs:

| What the computer sends | What the phone makes of it |
|---|---|
| a field it does not know | nothing |
| a tone, a run state or a file status it does not know | the one named in `contract/shapes.rs` |
| a button (`op`) it does not know | no button |
| nothing, where a release that is still kept has no such field | empty: null, false, 0, `""` or no rows |
| anything else that does not fit | an error on the page, never a blank that can be pressed on |

A write whose answer does not fit counts as unanswered. It may have happened, so it keeps its key
(`docs/mobile.md`, "A write happens once").

## How something new is offered

The computer says what can be done, in the answers themselves: a flag in `Can`, an `op`, an action
that is not `blocked`. A computer from before the flag does not send it, the phone reads that as
no, and the button is not there. There are no version numbers to compare and no second list of
abilities.

So anything new the phone can ask for ships with the answer that offers it, and a test asks for the
pair (`OFFERED` in `contract/tests.rs`). This goes for a new field of an existing request too: an
older computer would leave it out without a word. The field that offers it has to be one that older
computers do not send; one they already answer yes to says nothing.

A new field of an answer must mean, when empty, what was true before it existed. `stale: true` is
right; `fresh: false` would call every older computer's answer stale.

## When they cannot work together

Each route carries its own number. A change that older clients cannot live with is a new route,
`/v2/plan`, beside `/v1/plan` for as long as that can be kept up. The computer alone decides who is
behind, from the number it was asked for (`contract::behind`), and answers **426**:

- a higher number than it has: *studio runs Murdock 0.3.0, which is too old for this. Update it there:
  Settings › Updates, or `murdock update`.*
- a number it gave up: *Murdock here is too old for studio, which runs 0.9.0. Update Murdock on this
  device.*

This comes before anything else, so a pairing code is not used up by it. For a route or a request it
cannot make out, it says only that the older of the two has to be updated, since it cannot know which
that is. `/v1/machine` never changes its number.

Two desktops get the same answers. They no longer refuse to pair over the number itself.

## The record

`testdata/contract/next.json` is what this source says and takes: every route with its parameters,
every type, and samples of each. A file beside it, `0.1.0.json`, is the same as it was when that release went out. Rust
and the phone's own tests both read all of them:

- Every sample goes through the daemon's types and back unchanged.
- What an older phone sends is still taken, and what it reads is still there in the same type.
- The phone as it is now reads every older computer, and every older phone reads this one.
- The same for what two desktops say to each other. `/v1/usage` answers Murdock's own
  records and is not held.

In a debug build the daemon also checks each answer against the route table (`remote/routes.rs`, `remote/phone/routes.rs`).

| When | Do |
|---|---|
| You changed a type or a route | `just mobile-types`, and read what it did to `next.json` |
| A release goes out | nothing: `scripts/release.sh cut` keeps it. For a phone build on its own, `just mobile-types phone-0.2.0`, and commit the new file |
| A test says a release breaks | add beside what is there; or a `/v2` route, the old one named in `REPLACED` |
| A release is no longer worth supporting | delete its file |

No release is kept yet, since none has gone out. Until the first one is, a type may still change freely.

## Stable and nightly

**One track for now.** A second one is worth its cost when a bad build would reach people who did not
choose to test it, and today nobody but us runs Murdock. Two tracks mean two manifests to sign, two sets
of releases to answer for, and reports that have to say which.

Add **nightly** when others depend on stable. It is cheap then: a second manifest address for the
desktop, and TestFlight for the phone, which is that already. Any mix of tracks works by the rules
above, as flags say what each side can do. Only stable releases, and phone builds that reach the
store, are kept in the record. A nightly promises nothing to another nightly.
