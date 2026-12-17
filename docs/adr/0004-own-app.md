# Own app instead of Sure or Wealthfolio

Settles [ADR-0003](0003-beancount-and-fava-reopened.md): we build our own app. Both candidates were prototyped against the same checklist and the same dummy data on 2026-12-16 (branches `prototype/wealthfolio` and `prototype/sure`, results in `docs/prototypes/ledger-app-checklist.md`), and both pass the gate. The checklist's rule, that an own app wins only if both fail the gate or each fails several other points, is therefore overridden on purpose, for these reasons:

- Neither fits well enough. Wealthfolio is built around securities rather than household finances. Sure lacks the overviews the owner wants (all securities including sold ones in one table or graph, category trends over the years) and, with four processes, about 1 GB of RAM and a 19 s cold start, does not suit hosting that stops when idle.
- The switch from KMyMoney should bring the biggest possible improvement, and the prototypes gave the owner ideas neither app supports: the app as the statement archive, payees cleaned up and looked through intermediaries, exchange costs on transfers, German and Norwegian side by side.
- Building costs the owner little now that coding agents do most of the work; reports, login security and maintenance are ours for good, and that is accepted.

## Considered Options

- **Sure** with the missing views contributed upstream and a tested stop-when-idle setup: rejected; it closes two gaps but not the fit, and depends on a very fast-moving project.
- **Wealthfolio**: rejected; securities-centred, and TOTP would need a separate login provider.
