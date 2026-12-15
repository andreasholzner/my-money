# Triage Labels

This repo tracks work as stories in `docs/requirements.md` (see `issue-tracker.md`), which has
no labels. The five canonical triage roles map onto **story states**, plus what the story body
carries:

| Role in mattpocock/skills | In docs/requirements.md                                                                                                 | Meaning                                  |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------- | ---------------------------------------- |
| `needs-triage`            | **Backlog ⏳** with `**Notes:**` (not refined yet)                                                                       | The owner needs to evaluate this story   |
| `needs-info`              | **Backlog ⏳** with `**Notes:**` that end in an `Open questions:` paragraph                                              | Waiting on the owner for more information |
| `ready-for-agent`         | **Planned 📋** with `**Acceptance criteria:**`                                                                           | Fully specified, ready for an AFK agent  |
| `ready-for-human`         | **Planned 📋** with `**Acceptance criteria:**` and a `**Human:** <why it can't be delegated>` line                       | Requires the owner to do it              |
| `wontfix`                 | **De-scoped 🚫** with a closing `De-scoped (owner, YYYY-MM-DD): <reason>.` line                                          | Will not be actioned                     |

The format's other states are outside triage: **In progress 🚧** (being worked on) and
**Done ✅** (shipped).

Categories (`bug` / `enhancement`) aren't labelled: a story is an enhancement by default; a bug
is a story whose title or Notes says what is broken.

When a skill applies a role, change the story's state label **and** its icon in the story
index, and adjust the body as in the table. Agent briefs go into the story itself (its
acceptance criteria and Notes), not into a comment.
