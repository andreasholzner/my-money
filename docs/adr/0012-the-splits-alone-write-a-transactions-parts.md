# The splits module alone writes a transaction's parts, and keeps their origins to itself

A transaction's parts, each with a category and an amount, are written only by the splits module. Every caller names what it wants instead of writing rows: the owner sets a category, splits a transaction, undoes a split or confirms a proposed category. The app guesses a category or forgets it. KMyMoney's category is taken over (US-29). A re-read statement corrects an amount. A category is merged or deleted. A transaction joins a transfer or is dropped. The history is converted. Each operation leaves the parts adding up to the transaction's amount. Who made the parts is decided inside the module, in the order the owner, then KMyMoney, then the app's guess. Taking over KMyMoney's category therefore replaces a guess at once, and the app guesses no category for a transaction that has parts from the owner or from KMyMoney. When the owner categorizes a leg, the operation itself tells the transfers module that the leg is no transfer (ADR-0010), so no caller has to remember it. The origin of a part is private to the module. Readers that filter in SQL, such as the review list, the open legs of the transfers, the categorize pass and the rows, use conditions the module exports by name, as the transfers export `IN_TRANSFER`. Whether a transaction is held back from KMyMoney by a transfer the owner made stays with the transfers module. The take-over asks the transfers module about that before it asks the splits module.

This was decided in an architecture review (2026-12-22). Nine modules and the conversion wrote parts. The origin markers were exported from two modules and checked in seven. Three of the owner's operations each called the transfers module by hand, and undoing a split did not. Taking over KMyMoney's category left a guess in place next to it until the categorization ran again (ADR-0011), so the parts added up to the amount only at the end of a change.

## Considered Options

- **A module of its own for categorizing that writes the parts**: rejected. The categorize module is already the step that runs the passes in order (ADR-0011), and the splits module already holds the parts the owner makes.
- **The conversion left to write its own parts**, as the loader of the whole ledger: rejected. A rule with no exception can be checked by searching the code, and a later origin for the history's parts stays inside the module.
- **Readers asking a function in Rust, or joining a view, for who made the parts**: rejected. Readers that filter in SQL would lose their single query, and a view would need a migration for each change to the rules.
- **The take-over checking the owner's transfers as well**: rejected. The splits module would then decide about transfers, which ADR-0010 gives to the transfers module.
- **Undoing a split leaving the payee's transfers in place**: rejected. Undoing a split is the owner choosing a category, just as setting one is.

## Consequences

Tests set up parts only through the module's operations or through the converted history, never by inserting rows. Parts from the history and parts set by the owner still carry the same origin. Nothing tells them apart today, as a leg of the history is never guessed or taken over. Giving the history an origin of its own would be a change inside the module.
