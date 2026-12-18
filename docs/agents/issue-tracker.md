# Issue tracker: docs/requirements.md

This repo has no separate issue tracker. Work is tracked as **user stories** in a single file,
`docs/requirements.md`, which follows the owner's requirements.md format: load the
`requirements-md` skill before you change the file, and keep to its rules (sections, IDs, titles,
states, story index). If the file doesn't exist yet, create it from that skill's template.

## Vocabulary

- An **issue** or **ticket** is a **story** (`### US-N — Title`) in its area section.
- A **spec** or **parent issue** that spans several stories is a **step** in the `## Scheduling`
  table, which lists its stories and why the step comes where it does.
- Triage **state** is the story's state label and its icon in the story index; see
  `docs/agents/triage-labels.md`.
- Issue numbers are story IDs: `#7` or "issue 7" means `US-7`.

## Conventions

- **Create an issue**: add a story with the next free ID (one above the highest in use) to its
  area section, **and** add its row to the story index, in ID order, with padded columns.
  Unrefined stories carry `**Notes:**`; refined ones carry `**Acceptance criteria:**`.
- **Read an issue**: read the `### US-N — …` section, its index row, and any Scheduling step
  that lists it.
- **List issues**: read the story index; filter by state icon.
- **Sub-issues / grouping**: put the stories in a Scheduling step. A story split off from another
  says so in Notes: `Split off from US-M (owner, YYYY-MM-DD).`
- **Comment on an issue**: there are no comment threads. Fold the new information into the
  story's **Notes** (or criteria), dated when it records a finding or decision. Put long
  background in other docs and link to it.
- **Change state**: update the label in the story **and** the icon in the index row.
- **Start work**: set the story to 🚧 In progress as the first step of working on it, not
  leaving it 📋 Planned. It is committed with the work.
- **When it is done**: a story whose acceptance criteria are all covered by automated tests is
  closed as done (✅) in the commit that completes it. A story with a criterion that only the
  owner can check by hand (on the phone, on the deployed instance) stays 🚧 until the owner
  reports it checked.
- **Close as done**: set ✅ in both places and change nothing else (no "as built" notes); remove
  the story from Scheduling, and remove the step once all its stories are done.
- **Close as won't do**: set 🚫 in both places and append
  `De-scoped (owner, YYYY-MM-DD): <reason>.` Never delete a story or reuse its ID.
- **Decisions**: principles across stories go into ADRs in `docs/adr/`; link them from the story
  with `**Decisions:** US-N → ADR-000X`.

Keep stories in the owner's terms: no file or function references.

## When a skill says "publish to the issue tracker"

Add or update stories in `docs/requirements.md` as above. A multi-story spec becomes several
stories plus a Scheduling step; its background goes in their Notes or in a linked doc.

## When a skill says "fetch the relevant ticket"

Read the story section `US-N` in `docs/requirements.md`, together with its Scheduling step and
any ADRs it links.

## Wayfinding operations

Used by `/wayfinder`. Exploratory questions don't belong in requirements.md; keep them in
local scratch files and feed the outcome back into stories and ADRs.

- **Map**: `.scratch/<effort>/map.md` (the Notes / Decisions-so-far / Fog body).
- **Child ticket**: `.scratch/<effort>/issues/NN-<slug>.md`, numbered from `01`. A `Type:` line
  records the type (`research`/`prototype`/`grilling`/`task`); a `Status:` line records
  `claimed`/`resolved`.
- **Blocking**: a `Blocked by: NN, NN` line near the top. A ticket is unblocked when every file
  it lists is `resolved`.
- **Frontier**: the open, unblocked, unclaimed files in `.scratch/<effort>/issues/`; the lowest
  number wins.
- **Claim**: set `Status: claimed` and save before any work.
- **Resolve**: append the answer under `## Answer`, set `Status: resolved`, and append a pointer
  (gist + link) to the map's Decisions-so-far. Once the effort settles, record what it decided
  as stories (and ADRs) in `docs/requirements.md`.
