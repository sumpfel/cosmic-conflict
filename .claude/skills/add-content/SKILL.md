---
name: add-content
description: Add or change a unit, building, item or research in Cosmic Conflict. Use when asked for a new unit, building, resource, item or tech.
---

1. Read `docs/CONTENT.md` (rules, examples, all components).
2. Edit only `data/*.ron`. Ids are permanent: never rename or delete one, use `obsolete: true`.
3. A new building goes into some unit's `builds`, a new unit into some building's `trains`,
   otherwise the tests fail.
4. A new `model` key needs a generator in `tools/blender/`; reusing an existing model needs nothing.
5. Run `cargo test --workspace`. It must be green.
6. If you added a new component or file, update `docs/CONTENT.md`.
