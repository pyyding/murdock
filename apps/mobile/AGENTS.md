# The phone app

React Native (Expo) with iOS's own controls. What and why: `docs/mobile.md`.

**The loop.** `just phone up` (30 s; `just phone setup` once per machine), then edit: a saved file shows in about a second.
`just phone open 'change?repo=acme/billing-api&pr=1'` goes to a screen and `just phone` lists what uses it. `see` prints it as text, faster than `shot FILE.png`. After a Rust change, `just phone reset`.

- `just mobile-check` (2 s) is the whole check for a change in here alone.
- The phone's lint rules are in `lint/index.ts`.
- The daemon decides and the phone draws: a rule about a branch goes in `crates/core/src/remote/phone/`.
- A type that crosses is written in `wire.rs` there and its route in `routes.rs`, then `just mobile-types`. Change either as you like until the first release: nothing older has to keep working (`docs/contract.md`).
- Controls are SwiftUI's (`@expo/ui/swift-ui`) and bars are `Stack.Toolbar`. Colours, code sizes and symbols come from `src/ui/theme.ts`.
- Anything that moves a branch shows its plan (`confirm.tsx`) and asks for Face ID first.
- Try it upright, sideways and dark: `just phone turn side`, `just phone up dark`.
