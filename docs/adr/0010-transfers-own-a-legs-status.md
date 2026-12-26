# The transfers own what a leg is as part of a transfer, stored as its status; where a leg came from is a fact of its own

What a leg is as part of a transfer is stored on the leg as its status, one of `plain`, `history`, `matched`, `joined`, `proposed`, `open` and `not_transfer`, and only the transfers module writes it: matching, the owner joining, undoing and rejecting transfers or setting a leg to be one to another account, and the owner categorizing a leg. Next to it the leg keeps which of the owner's accounts it is a transfer to and whether the owner said so or the app derived it, from the other party's IBAN or the payee: what is known of the other account outlives the status, as a leg the owner set to go to an account that is matched and then taken apart is an open transfer the owner set again. Where a leg came from, the history, a statement or an account's opening balance, is a fact stored with it, not inferred from whether it has a statement. What the owner may do with a leg (set its category or payee, split it, join it with another, undo its transfer) is answered by the transfers module from its status and facts, and the server sends the answer with each row, so the app shows only what is allowed and keeps no rules of its own. A leg of a trade and an opening balance have no category and are never split; the review list and the guessing of categories take only legs read from a statement. Tests reach a status only through the operations that set it.

This was decided in an architecture review (2026-12-22): the state of a leg was a combination of eight columns and tables that the review list, the open transfers, the guessing of categories, setting a category, splitting and the rows each read with a query of their own, and the copies had drifted: one refused trades, another did not; one took legs without a statement, another did not.

**Addendum (2026-12-22, US-80):** a leg may also be derived, the leg of a transfer on an account without imported statements booked from the other leg's statement, or such an account's result at closing; both are sources of their own. The transfers module books and takes away the derived legs of transfers as part of matching; such a transfer is `matched`, and the owner may undo it like one of two imported legs.

## Considered Options

- **Only reading in one place**, a module that classifies legs while the writes stay where they were: rejected, as nothing would then keep the writers to combinations the classification knows.
- **Conditions in SQL handed to readers**, each status a condition on the old columns: rejected, as readers would still need the module's table names, and every query would still read the eight columns.
- **A view in a migration**: rejected, as each change to the rules would need a migration, and the rules could not be tested as code.
- **The status also saying who set the other account** (`open` and `open_by_payee`): rejected, as a matched or proposed leg must still know it.

## Consequences

The status is stored, so it can only be as current as the last change that set it: every change to the ledger ends with matching, which sets it anew where matching decides it. The app loads the rows it shows again after each of the owner's changes, since one change may change the status of others.

**Addendum (2026-12-26, US-82):** a leg of the history may be an open transfer, when the conversion leaves out the other leg because its account's statements replace that account's history, as for the Minveo depot's cash account; matching then takes it like a leg of a statement and joins it with the imported leg. Every other leg of the history stays as it was, never joined.
