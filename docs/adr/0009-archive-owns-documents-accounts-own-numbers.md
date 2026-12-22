# The statement archive owns its documents; accounts are referred to by id, and every change ends with the archive and the import in step

**Status:** amended by [ADR-0011](0011-every-change-ends-with-the-categorization-in-step.md): every change also ends with the categorization in step, a step of its own after the import.

The statement archive is the only part of the app that reads or writes the documents and their files: where a document is filed, how, and where its PDF lies. It does not own accounts, although its documents are filed under them: accounts, with their name, number and IBAN, belong to the accounts, which also own the rule for which account a printed IBAN or number belongs to, so that the account a statement is filed under and a number refused as taken by another account follow the same rule. A document refers to its account by the account's id, never by its name, so renaming an account leaves the archive as it is. An account's folder is named after its IBAN, or else its number; an account with neither has no folder, and its documents lie in its bank's folder until it gets one. Every change to accounts or documents is made under one lock and ends by putting every document where it belongs under the accounts as they are now, and by bringing the import in step; no caller does either by hand. This was decided in an architecture review (2026-12-21), after a number written in two ways had moved the documents filed by hand in one of them only.

## Considered Options

- **The archive gives an account its number**, since the number is there to file statements under it: rejected, because accounts will be created and edited on their own, and documents belong to an account without owning it.
- **One step for each kind of change to an account** (number changed, renamed, deleted): rejected for one step that puts every document where it belongs, which needs no new step when accounts can be edited in new ways.

## Consequences

Converting the KMyMoney history again replaces the accounts with new ones, so documents filed by hand under an account go back to the list to file. This is accepted: the conversion is run again only while the app is being developed, not once it is in use.
