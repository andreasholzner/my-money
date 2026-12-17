# The ledger lives on the hosted server, backed up to ownCloud

**Status:** amended: the backup part is replaced by [ADR-0005](0005-backups-pulled-by-a-notebook-binary.md); backups no longer go to ownCloud.

Categories are set in a UI, also from the phone, so the application writes to the ledger. The master copy of the ledger therefore lives with the hosted application, and regular automatic backups (a dump plus an export in an open format) go to ownCloud. This reverses the earlier plan, in which ownCloud held the only copy and the server fetched a read-only copy on boot; writing a database straight into a synced folder is not safe. Because the server now holds the master copy with write access, it needs a real login with TOTP two-factor, not basic auth alone.

## Considered Options

- Ledger stays in ownCloud, categorizing only on the desktop, phone read-only: rejected, categorizing on the phone is wanted.
- A host the owner controls more (VPS, home server): not needed; the Home Assistant box stays for home automation only.
