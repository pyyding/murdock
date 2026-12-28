# What a review asks here

Ask these on every change, beside looking for bugs. A finding from 1 to 3 is worth as much as a bug.

1. **Is there something more fundamental?** Where the change treats one case of a problem that can come back
   elsewhere, name duct tape as such and the shape that rules out the whole kind.
2. **Could it be simpler or smaller?** Judge as a senior engineer from Stripe would: each rule in one place, no option
   or layer nobody asked for. Name what to take out.
3. **Does it weaken a test, a check or a guard?** A looser pattern, an ignored case, a higher limit, a seed removed. Say
   so even where it is right.
4. **Nobody uses this yet.** Report code that handles data, settings or setups of an earlier version as extra. Never ask for such code.

Hold the change to the rules under "Never" and "Writing code" in the file below.

@AGENTS.md

A finding names the input or state that shows it, in a case that can really occur. Real but unsure when it would occur: a `nit`.
