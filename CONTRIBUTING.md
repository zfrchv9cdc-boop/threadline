# Helping out

Reports of what confused you are as welcome as code.

**Before you change code**
- Build with `cargo run --example package` and `cargo build --examples`, then run `cargo test` and `node --test tests/memory.test.mjs tests/install.test.mjs`. The tests use temporary folders and never touch your own notes.
- New behaviour needs a test. A fixed bug needs a test that failed before.
- Prefer less code, and no new dependencies without a good reason.

**If you change how notes are found**
- Choose settings with `tests/samples/practice.json` only. Measure with `first` and `final`, and report what you get, better or worse.
- Showing a note that does not belong is worse than missing one.

**Never include** real notes, chats, names or keys, in code, tests or pictures. Everything in the samples is invented.
