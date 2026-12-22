# Every change ends with the categorization in step, a step of its own after the import

Every change to the ledger ends in three steps, named one after the other where the change is made: the documents are put where they belong, the import is brought in step with the archive, and the categorization is brought in step with the ledger. The categorization is what the app works out itself to sort each transaction: its payee from the statement text, whether it is a transfer, matched or proposed, and its category, set automatically or proposed. It is worked out anew from the whole ledger, and gives way wherever the owner set something. The categorize module owns the order of its passes and the reasons for it: the payees first, as a payee the owner set to be a transfer makes its legs transfers (US-47); then the transfers; then the payees again, as a matched leg has none and a leg taken apart needs one; then the results of closed accounts without imported statements (US-80), as what is left on one follows from the legs the transfers derive; and the categories last, as a transfer gets none. The exchange rates the transfers need are fetched before the passes begin, as they come from outside. The import only brings the statements in step and categorizes nothing. Each pass stays with the module whose state it writes: a transfer taken apart is given its payee again by the transfers module, which alone takes transfers apart (ADR-0010). Which split is the app's and which the owner's stays with the splits; the categorize module only sets the order.

This was decided in an architecture review (2026-12-22): the four passes ran at the end of the import's catching up, so a reader of a change saw the import and did not expect categorizing behind it, and why the passes run in their order was written only in comments inside the import.

## Considered Options

- **A module of its own beside `categorize.rs`**: rejected, as two modules named for categorizing would confuse; the categorize module already held the last pass and becomes the step.
- **The categorization called from within the import, moved into a module of its own**: rejected, as categorizing would still be hidden behind the import.
- **The categorize module also owning which payee, transfer and category the owner set and which the app** (the `*_derived` columns and the origins of a split): rejected for now, as the splits are to be written by the split module alone, which keeps their origins to itself.
- **Taking a transfer apart and giving its leg a payee again as steps the categorize module calls**: rejected, as the transfers module would then show a step that callers must remember to call first.
- **Names**: "interpretations" means what the owner decides; "guesses" sounds unsure of what it works out; "automatic interpretation", "inference" and "derivation" did not fit, the last also meaning a derived transaction.

## Consequences

The categorization is worked out after every change, the owner's own included, as before. Categorizing only what a change touched is not part of this decision; it would be decided within the categorize module.
